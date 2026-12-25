//! Debounced Windows storage hot-plug watcher using `CM_Register_Notification`.
//!
//! Emits [`StorageEvent::DiskListChanged`] on an `mpsc::Receiver` after a 300–500 ms debounce
//! window so rapid volume arrival/removal bursts coalesce into a single refresh event.

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use thiserror::Error;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
    CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
    CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_0, CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
    CM_Register_Notification, CM_Unregister_Notification, CR_SUCCESS, HCMNOTIFICATION,
};
use windows::Win32::System::Ioctl::{GUID_DEVINTERFACE_DISK, GUID_DEVINTERFACE_VOLUME};
use windows::core::GUID;

/// Default debounce window matching PRD FR-ENUM-6 / task 013 (300–500 ms).
pub const DEFAULT_HOTPLUG_DEBOUNCE: Duration = Duration::from_millis(400);

/// Event emitted when Windows reports storage device or volume interface changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageEvent {
    DiskListChanged,
}

/// Errors returned when registering storage hot-plug notifications.
#[derive(Debug, Error)]
pub enum HotPlugError {
    #[error("CM_Register_Notification failed (CONFIGRET {code})")]
    RegisterFailed { code: u32 },
    #[error("failed to spawn hot-plug debounce thread")]
    SpawnThread(#[source] std::io::Error),
}

struct OwnedCmNotification(HCMNOTIFICATION);

// SAFETY: `CM_Unregister_Notification` is thread-safe and valid to call from the owner's Drop.
unsafe impl Send for OwnedCmNotification {}

impl Drop for OwnedCmNotification {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Exclusively owned notification handle; Windows waits for active callbacks.
            let _ = unsafe { CM_Unregister_Notification(self.0) };
        }
    }
}

#[derive(Default)]
struct DebounceState {
    pending_deadline: Option<Instant>,
    stopped: bool,
}

struct DebounceTrigger {
    state: Mutex<DebounceState>,
    condvar: Condvar,
    debounce: Duration,
}

impl DebounceTrigger {
    fn new(debounce: Duration) -> Self {
        Self {
            state: Mutex::new(DebounceState::default()),
            condvar: Condvar::new(),
            debounce,
        }
    }

    fn record_event(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.stopped {
            guard.pending_deadline = Some(Instant::now() + self.debounce);
            self.condvar.notify_one();
        }
    }

    fn stop(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.stopped = true;
        guard.pending_deadline = None;
        self.condvar.notify_all();
    }
}

/// RAII handle keeping OS hot-plug notifications and the debounce thread alive.
///
/// Dropping this watcher unregisters all Windows callbacks first, stops the debounce thread,
/// joins it, and only then releases the raw callback context.
pub struct HotPlugWatcher {
    registrations: Vec<OwnedCmNotification>,
    trigger: Arc<DebounceTrigger>,
    raw_ctx: *const DebounceTrigger,
    worker: Option<JoinHandle<()>>,
}

// SAFETY: All fields are synchronized or uniquely owned and only accessed during `Drop`.
unsafe impl Send for HotPlugWatcher {}

impl HotPlugWatcher {
    /// Starts watching disk and volume interfaces using [`DEFAULT_HOTPLUG_DEBOUNCE`].
    pub fn start() -> Result<(Self, Receiver<StorageEvent>), HotPlugError> {
        Self::start_with_debounce(DEFAULT_HOTPLUG_DEBOUNCE)
    }

    /// Starts watching disk and volume interfaces with an explicit debounce window.
    pub fn start_with_debounce(
        debounce: Duration,
    ) -> Result<(Self, Receiver<StorageEvent>), HotPlugError> {
        let (tx, rx) = mpsc::channel();
        let trigger = Arc::new(DebounceTrigger::new(debounce));
        let worker =
            spawn_debouncer(Arc::clone(&trigger), tx).map_err(HotPlugError::SpawnThread)?;

        let raw_ctx = Arc::into_raw(Arc::clone(&trigger));
        let mut registrations = Vec::with_capacity(2);
        for class_guid in [GUID_DEVINTERFACE_DISK, GUID_DEVINTERFACE_VOLUME] {
            match register_interface(class_guid, raw_ctx) {
                Ok(handle) => registrations.push(handle),
                Err(err) => {
                    // Ensure all callbacks stop before stopping worker and reclaiming `raw_ctx`.
                    registrations.clear();
                    trigger.stop();
                    let _ = worker.join();
                    // SAFETY: `registrations` is empty so no callbacks can observe `raw_ctx`.
                    unsafe { drop(Arc::from_raw(raw_ctx)) };
                    return Err(err);
                }
            }
        }

        Ok((
            Self {
                registrations,
                trigger,
                raw_ctx,
                worker: Some(worker),
            },
            rx,
        ))
    }
}

impl Drop for HotPlugWatcher {
    fn drop(&mut self) {
        // 1. Unregister Windows callbacks synchronously before touching `raw_ctx`.
        self.registrations.clear();
        // 2. Stop and join debounce worker.
        self.trigger.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        // 3. Reclaim raw context reference now that no callbacks can fire.
        if !self.raw_ctx.is_null() {
            // SAFETY: Matches `Arc::into_raw` in `start_with_debounce`.
            unsafe { drop(Arc::from_raw(self.raw_ctx)) };
            self.raw_ctx = std::ptr::null();
        }
    }
}

fn register_interface(
    class_guid: GUID,
    raw_ctx: *const DebounceTrigger,
) -> Result<OwnedCmNotification, HotPlugError> {
    let filter = CM_NOTIFY_FILTER {
        cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
        Flags: 0,
        FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
        Reserved: 0,
        u: CM_NOTIFY_FILTER_0 {
            DeviceInterface: CM_NOTIFY_FILTER_0_0 {
                ClassGuid: class_guid,
            },
        },
    };
    let mut handle = HCMNOTIFICATION::default();
    // SAFETY: `filter` stays live during registration; `raw_ctx` stays valid until after
    // `CM_Unregister_Notification` returns in `HotPlugWatcher::drop`.
    let ret = unsafe {
        CM_Register_Notification(
            &filter,
            Some(raw_ctx.cast::<c_void>()),
            Some(cm_notify_callback),
            &mut handle,
        )
    };
    if ret != CR_SUCCESS {
        return Err(HotPlugError::RegisterFailed { code: ret.0 });
    }
    Ok(OwnedCmNotification(handle))
}

unsafe extern "system" fn cm_notify_callback(
    _hnotify: HCMNOTIFICATION,
    context: *const c_void,
    action: CM_NOTIFY_ACTION,
    _event_data: *const CM_NOTIFY_EVENT_DATA,
    _event_data_size: u32,
) -> u32 {
    if context.is_null() {
        return 0;
    }
    if action != CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL
        && action != CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL
    {
        return 0;
    }
    // SAFETY: `context` points to a live `DebounceTrigger` kept alive until unregistration completes.
    let trigger = unsafe { &*context.cast::<DebounceTrigger>() };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        trigger.record_event();
    }));
    0
}

fn spawn_debouncer(
    trigger: Arc<DebounceTrigger>,
    tx: Sender<StorageEvent>,
) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("crabbypart-hotplug-debounce".to_owned())
        .spawn(move || {
            let mut guard = trigger.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if guard.stopped {
                    break;
                }
                let Some(deadline) = guard.pending_deadline else {
                    guard = trigger
                        .condvar
                        .wait(guard)
                        .unwrap_or_else(|e| e.into_inner());
                    continue;
                };

                let now = Instant::now();
                if now >= deadline {
                    guard.pending_deadline = None;
                    drop(guard);
                    if tx.send(StorageEvent::DiskListChanged).is_err() {
                        break;
                    }
                    guard = trigger.state.lock().unwrap_or_else(|e| e.into_inner());
                } else {
                    let wait_for = deadline - now;
                    let (next_guard, _) = trigger
                        .condvar
                        .wait_timeout(guard, wait_for)
                        .unwrap_or_else(|e| e.into_inner());
                    guard = next_guard;
                }
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounce_coalesces_burst_into_single_disk_list_changed_event() {
        let (tx, rx) = mpsc::channel();
        let trigger = Arc::new(DebounceTrigger::new(Duration::from_millis(80)));
        let worker = spawn_debouncer(Arc::clone(&trigger), tx).expect("spawn debouncer");

        for _ in 0..5 {
            trigger.record_event();
            thread::sleep(Duration::from_millis(15));
        }

        let first = rx
            .recv_timeout(Duration::from_millis(500))
            .expect("should emit coalesced event");
        assert_eq!(first, StorageEvent::DiskListChanged);
        assert!(
            rx.recv_timeout(Duration::from_millis(120)).is_err(),
            "burst must coalesce into a single event"
        );

        // Second distinct change after debounce emits a fresh event.
        trigger.record_event();
        let second = rx
            .recv_timeout(Duration::from_millis(500))
            .expect("should emit second event");
        assert_eq!(second, StorageEvent::DiskListChanged);

        trigger.stop();
        worker.join().expect("join debouncer");
    }

    #[test]
    fn watcher_registers_and_shuts_down_cleanly() {
        let (watcher, _rx) = HotPlugWatcher::start().expect("register CM notifications");
        drop(watcher);
    }
}
