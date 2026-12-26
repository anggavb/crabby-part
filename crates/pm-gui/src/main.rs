//! CrabbyPart desktop GUI application (Slint).

mod apply_ui;
mod crash_watch;
mod disk_view_ui;
mod merge_move_ui;
mod queue_ui;
mod settings_ui;
mod shrink_extend_ui;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use apply_ui::{
    FingerprintCheckResult, build_apply_summary, can_run_plan, format_duration_estimate,
};
use disk_view_ui::{
    DiskBlockerKind, LayoutItemView, build_disk_cards, build_partition_detail, detect_disk_blocker,
    format_size,
};
use merge_move_ui::{
    MoveResizeDragHandle, MoveResizeState, build_merge_operation, build_move_resize_operation,
    evaluate_merge,
};
use pm_engine::{
    AppPaths, AppSettings, IssueContext, IssueReport, Language, LogLevel, LogRingBuffer,
    MergeHashMode, ReportKind, UnitMode,
};
use pm_model::{DiskLayout, LayoutItem, PartitionInfo, evaluate_partition_capabilities};
use pm_planner::{CompileOptions, ExecutionMode, HashMode, PlannerConfig, UnallocatedRange};
use pm_platform::{BitLockerProbeState, EnumeratedDisk, HotPlugWatcher, StorageEvent};
use queue_ui::{QueueController, adjacent_unallocated};
use settings_ui::{
    SettingsDraft, alignment_to_index, apply_settings_draft, data_location_label,
    language_to_index, merge_hash_to_index, move_chunk_to_index, resolve_language,
    unit_mode_to_index,
};
use shrink_extend_ui::{
    ShrinkEstimateInput, SpacePlacement, build_extend_operation, build_shrink_operation,
    bytes_to_slider, evaluate_extend, evaluate_shrink, parse_size_input, slider_to_bytes,
};
use slint::{ModelRc, VecModel};

slint::include_modules!();

const GITHUB_REPO_URL: &str = "https://github.com/anggavb/crabby-part";
const GITHUB_ISSUES_URL: &str = "https://github.com/anggavb/crabby-part/issues";
const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

enum WorkerCmd {
    Refresh,
}

#[derive(Clone)]
struct ShrinkSession {
    disk_number: u32,
    layout: DiskLayout,
    part: PartitionInfo,
    new_size: u64,
    placement: SpacePlacement,
    split_before: Option<u64>,
}

#[derive(Clone)]
struct ExtendSession {
    disk_number: u32,
    layout: DiskLayout,
    part: PartitionInfo,
    new_size: u64,
    max_bytes: u64,
}

#[derive(Clone)]
struct MergeCandidateMeta {
    unalloc: Option<UnallocatedRange>,
    part: Option<PartitionInfo>,
    label: String,
    meta: String,
    checked: bool,
    disabled: bool,
    disabled_reason: String,
}

#[derive(Clone)]
struct MergeSession {
    disk_number: u32,
    layout: DiskLayout,
    target: PartitionInfo,
    candidates: Vec<MergeCandidateMeta>,
    folder_override: Option<String>,
    auto_extend: bool,
}

#[derive(Clone)]
struct MoveSession {
    disk_number: u32,
    layout: DiskLayout,
    part: PartitionInfo,
    state: MoveResizeState,
}

struct AppState {
    paths: Option<AppPaths>,
    settings: AppSettings,
    log_buffer: Option<LogRingBuffer>,
    pending_crash_file: Option<String>,
    active_report: IssueReport,
    disks: Vec<EnumeratedDisk>,
    selected_disk: Option<usize>,
    selected_item: Option<usize>,
    current_layout_views: Vec<LayoutItemView>,
    queue: QueueController,
    shrink_session: Option<ShrinkSession>,
    extend_session: Option<ExtendSession>,
    merge_session: Option<MergeSession>,
    move_session: Option<MoveSession>,
    worker_tx: mpsc::Sender<WorkerCmd>,
}

thread_local! {
    static UI_STATE: RefCell<Option<Rc<RefCell<AppState>>>> = const { RefCell::new(None) };
}

fn main() -> Result<(), slint::PlatformError> {
    let paths = AppPaths::resolve().ok();
    let log_guard = paths.as_ref().and_then(|p| {
        pm_engine::install_panic_hook(p.clone(), IssueContext::default);
        pm_engine::init_logging(p).ok()
    });
    let log_buffer = log_guard.as_ref().map(pm_engine::LoggingGuard::buffer);

    let settings = paths
        .as_ref()
        .and_then(|p| AppSettings::load(&p.settings_path()).ok())
        .map_or_else(AppSettings::default, |loaded| loaded.settings);

    let os_locale = sys_locale::get_locale();
    let active_lang = resolve_language(settings.language, os_locale.as_deref());
    apply_translation(active_lang);

    let detected_crash = paths
        .as_ref()
        .and_then(crash_watch::find_unacknowledged_crash_report);
    let (pending_crash_file, active_report, from_prev_session) = match detected_crash {
        Some((file_name, report)) => (Some(file_name), report, true),
        None => (None, default_issue_report(ReportKind::Bug), false),
    };

    let (worker_tx, worker_rx) = mpsc::channel::<WorkerCmd>();
    let state = Rc::new(RefCell::new(AppState {
        paths,
        settings,
        log_buffer,
        pending_crash_file,
        active_report,
        disks: Vec::new(),
        selected_disk: None,
        selected_item: None,
        current_layout_views: Vec::new(),
        queue: QueueController::new(),
        shrink_session: None,
        extend_session: None,
        merge_session: None,
        move_session: None,
        worker_tx: worker_tx.clone(),
    }));

    let window = MainWindow::new()?;
    window.set_current_language(active_lang.into());
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    window.set_build_date(env!("CRABBYPART_BUILD_DATE").into());
    {
        let st = state.borrow();
        window.set_data_location(data_location_label(st.paths.as_ref()).into());
        sync_unit_and_align_labels(&window, &st.settings);
        sync_settings_to_window(&window, &st.settings);
        if from_prev_session {
            window.set_crash_is_crash(true);
            window.set_crash_from_previous_session(true);
            window.set_crash_markdown_preview(st.active_report.to_markdown().into());
            window.set_active_dialog(ActiveDialog::CrashReport);
        }
    }

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        language = active_lang,
        "CrabbyPart GUI started"
    );

    wire_language_and_links(&window, Rc::clone(&state));
    wire_disk_workspace(&window, Rc::clone(&state));
    wire_queue_and_m2_dialogs(&window, Rc::clone(&state));
    wire_settings_dialog(&window, Rc::clone(&state));
    wire_logs_dialog(&window, Rc::clone(&state));
    wire_crash_report_dialog(&window, Rc::clone(&state));
    wire_licenses_dialog(&window);

    let _hotplug_watcher = start_enumeration_worker(window.as_weak(), worker_rx, worker_tx);
    let _keep_alive = log_guard;
    window.run()
}

fn planner_config(settings: &AppSettings) -> PlannerConfig {
    PlannerConfig {
        alignment_bytes: settings.alignment_bytes,
        merge_margin_percent: u64::from(settings.merge_margin_percent),
        merge_margin_min_bytes: settings.merge_margin_min_bytes,
        allow_auto_extend_for_merge: true,
        allow_preos_shrink_min: true,
        ..PlannerConfig::default()
    }
}

fn compile_options(settings: &AppSettings) -> CompileOptions {
    CompileOptions {
        run_online_first: settings.run_online_first,
        merge_hash_mode: match settings.merge_hash_mode {
            MergeHashMode::Full => HashMode::Full,
            MergeHashMode::Sample => HashMode::Sampling,
        },
        ..CompileOptions::default()
    }
}

fn selected_base_and_effective_part(st: &AppState) -> Option<(DiskLayout, usize, PartitionInfo)> {
    let disk_idx = st.selected_disk?;
    let entry = st.disks.get(disk_idx)?;
    let item_idx = st.selected_item?;
    let eff = st.queue.effective_layout(&entry.layout);
    let part = match eff.items.get(item_idx)? {
        LayoutItem::Partition(p) => p.clone(),
        LayoutItem::Unallocated { .. } => return None,
    };
    Some((entry.layout.clone(), item_idx, part))
}

fn part_title(part: &PartitionInfo) -> String {
    part.drive_letter()
        .map(|c| format!("{c}: {}", part.label.as_deref().unwrap_or("Partition")))
        .or_else(|| part.label.clone())
        .or_else(|| part.gpt_name.clone())
        .unwrap_or_else(|| "Partition".to_owned())
}

fn start_enumeration_worker(
    weak: slint::Weak<MainWindow>,
    worker_rx: mpsc::Receiver<WorkerCmd>,
    worker_tx: mpsc::Sender<WorkerCmd>,
) -> Option<HotPlugWatcher> {
    let weak_worker = weak.clone();
    thread::spawn(move || {
        loop {
            let weak_start = weak_worker.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = weak_start.upgrade() {
                    win.set_is_enumerating(true);
                }
            });

            let result = pm_platform::enumerate_disks_full();
            let weak_done = weak_worker.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(win) = weak_done.upgrade() else {
                    return;
                };
                win.set_is_enumerating(false);
                UI_STATE.with(|cell| {
                    if let Some(rc) = cell.borrow().as_ref() {
                        let mut st = rc.borrow_mut();
                        match result {
                            Ok(report) => {
                                let count = report.disks.len();
                                let bl_unavailable = matches!(
                                    report.bitlocker_probe,
                                    BitLockerProbeState::Unavailable { .. }
                                );
                                st.disks = report.disks;
                                st.selected_disk = if st.disks.is_empty() {
                                    None
                                } else {
                                    Some(
                                        st.selected_disk
                                            .unwrap_or(0)
                                            .min(st.disks.len().saturating_sub(1)),
                                    )
                                };
                                win.set_bitlocker_probe_unavailable(bl_unavailable);
                                win.set_enum_error_message("".into());
                                win.set_status_text(format!("{count} disk(s) loaded").into());
                                refresh_disk_models(&win, &mut st);
                            }
                            Err(err) => {
                                tracing::warn!(error = %err, "disk enumeration failed");
                                win.set_enum_error_message(err.to_string().into());
                                win.set_status_text("Enumeration failed".into());
                            }
                        }
                    }
                });
            });

            match worker_rx.recv() {
                Ok(WorkerCmd::Refresh) => continue,
                Err(_) => break,
            }
        }
    });

    match HotPlugWatcher::start() {
        Ok((watcher, events_rx)) => {
            let weak_hp = weak;
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = weak_hp.upgrade() {
                    win.set_hotplug_active(true);
                }
            });
            thread::spawn(move || {
                while let Ok(StorageEvent::DiskListChanged) = events_rx.recv() {
                    if worker_tx.send(WorkerCmd::Refresh).is_err() {
                        break;
                    }
                }
            });
            Some(watcher)
        }
        Err(err) => {
            tracing::warn!(error = %err, "hot-plug watcher unavailable");
            None
        }
    }
}

fn wire_disk_workspace(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    UI_STATE.with(|cell| {
        *cell.borrow_mut() = Some(Rc::clone(&state));
    });

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_select_disk(move |idx| {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let mut st = state.borrow_mut();
            let u = idx.max(0) as usize;
            if u < st.disks.len() {
                st.selected_disk = Some(u);
                st.selected_item = None;
                win.set_ctx_visible(false);
                refresh_disk_models(&win, &mut st);
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_select_item(move |idx| {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let mut st = state.borrow_mut();
            st.selected_item = Some(idx.max(0) as usize);
            sync_selection_and_toolbar(&win, &st);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_context_menu(move |idx, x, y| {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let mut st = state.borrow_mut();
            let u = idx.max(0) as usize;
            st.selected_item = Some(u);
            sync_selection_and_toolbar(&win, &st);
            if let Some(view) = st.current_layout_views.get(u) {
                let header = if view.is_unallocated {
                    format!("Unallocated ({})", view.capacity_label)
                } else if view.mount_path == "—" {
                    format!(
                        "{} ({} · {})",
                        view.label, view.fs_label, view.capacity_label
                    )
                } else {
                    format!(
                        "{} {} ({} · {})",
                        view.mount_path, view.label, view.fs_label, view.capacity_label
                    )
                };
                win.set_ctx_item_index(idx);
                win.set_ctx_header(header.into());
                win.set_ctx_blocked(view.blocked);
                win.set_ctx_can_shrink(view.can_shrink);
                win.set_ctx_can_extend(view.can_extend);
                win.set_ctx_can_merge(view.can_merge);
                win.set_ctx_can_move(view.can_move);
                win.set_ctx_blocker_hint(view.blocker_hint.clone().into());
                win.set_ctx_x(x);
                win.set_ctx_y(y);
                win.set_ctx_visible(true);
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_partition_detail(move |idx| {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let st = state.borrow();
            let Some(disk_idx) = st.selected_disk else {
                return;
            };
            let Some(entry) = st.disks.get(disk_idx) else {
                return;
            };
            let eff = st.queue.effective_layout(&entry.layout);
            if let Some(detail) =
                build_partition_detail(&eff, idx.max(0) as usize, st.settings.unit_mode)
            {
                win.set_detail_data(PartitionDetailData {
                    title: detail.title.into(),
                    offset_range: detail.offset_range.into(),
                    partition_guid: detail.partition_guid.into(),
                    cluster_sector_bitlocker: detail.cluster_sector_bitlocker.into(),
                    ntfs_dirty_flags: detail.ntfs_dirty_flags.into(),
                    bounds_compare: detail.bounds_compare.into(),
                });
                win.set_active_dialog(ActiveDialog::PartitionDetail);
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_refresh_disks(move || {
            let st = state.borrow();
            if st.queue.needs_refresh_confirmation() {
                if let Some(win) = weak.upgrade() {
                    win.set_active_dialog(ActiveDialog::RefreshConfirm);
                }
            } else {
                let _ = st.worker_tx.send(WorkerCmd::Refresh);
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_confirm_refresh_clicked(move || {
            let mut st = state.borrow_mut();
            st.queue.clear();
            let tx = st.worker_tx.clone();
            if let Some(win) = weak.upgrade() {
                win.set_active_dialog(ActiveDialog::None);
                refresh_disk_models(&win, &mut st);
            }
            let _ = tx.send(WorkerCmd::Refresh);
        });
    }
}

fn wire_queue_and_m2_dialogs(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    // Queue Undo / Redo / Remove / Clear
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_undo_clicked(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.queue.undo();
            refresh_disk_models(&win, &mut st);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_redo_clicked(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.queue.redo();
            refresh_disk_models(&win, &mut st);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_remove_pending_op(move |idx| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.queue.remove_at(idx.max(0) as usize);
            refresh_disk_models(&win, &mut st);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_clear_queue_clicked(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.queue.clear();
            refresh_disk_models(&win, &mut st);
        });
    }

    // Shrink Dialog
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_shrink(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let Some((base_layout, _idx, part)) = selected_base_and_effective_part(&st) else {
                return;
            };
            let initial_new = part
                .size_bytes
                .saturating_sub(part.free_bytes.unwrap_or(0) / 2);
            let session = ShrinkSession {
                disk_number: base_layout.disk.number,
                layout: base_layout,
                part,
                new_size: initial_new,
                placement: SpacePlacement::Right,
                split_before: None,
            };
            sync_shrink_to_window(&win, &session, &st.settings);
            st.shrink_session = Some(session);
            win.set_active_dialog(ActiveDialog::Shrink);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_shrink_slider_changed(move |frac| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(session) = &mut st.shrink_session {
                let min = session
                    .part
                    .used_bytes
                    .unwrap_or(0)
                    .min(session.part.size_bytes);
                session.new_size =
                    slider_to_bytes(frac, min, session.part.size_bytes, settings.alignment_bytes);
                sync_shrink_to_window(&win, session, &settings);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_shrink_size_edited(move |text| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(session) = &mut st.shrink_session
                && let Some(bytes) = parse_size_input(text.as_str(), settings.unit_mode)
            {
                session.new_size = bytes;
                sync_shrink_to_window(&win, session, &settings);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_shrink_placement_changed(move |idx| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(session) = &mut st.shrink_session {
                session.placement = SpacePlacement::from_index(idx);
                sync_shrink_to_window(&win, session, &settings);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_shrink_split_before_edited(move |text| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(session) = &mut st.shrink_session {
                session.split_before = parse_size_input(text.as_str(), settings.unit_mode);
                sync_shrink_to_window(&win, session, &settings);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_shrink_add_to_queue(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let Some(session) = st.shrink_session.clone() else {
                return;
            };
            if let Ok(preview) = evaluate_shrink(
                &session.part,
                &ShrinkEstimateInput::default(),
                st.settings.alignment_bytes,
                session.new_size,
                session.placement,
                session.split_before,
            ) && let Ok(op) =
                build_shrink_operation(session.disk_number, &session.part, &preview)
            {
                let cfg = planner_config(&st.settings);
                match st.queue.push_operation(&session.layout, cfg, op) {
                    Ok(()) => {
                        win.set_active_dialog(ActiveDialog::None);
                        refresh_disk_models(&win, &mut st);
                    }
                    Err(err) => win.set_shrink_validation_message(err.to_string().into()),
                }
            }
        });
    }

    // Extend Dialog
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_extend(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let Some((base_layout, _idx, part)) = selected_base_and_effective_part(&st) else {
                return;
            };
            let eff = st.queue.effective_layout(&base_layout);
            let max_bytes = pm_planner::compute_max_extend_size(
                &eff.disk,
                &part,
                &eff,
                st.settings.alignment_bytes,
                None,
            )
            .unwrap_or(part.size_bytes);
            let session = ExtendSession {
                disk_number: base_layout.disk.number,
                layout: base_layout,
                new_size: max_bytes,
                part,
                max_bytes,
            };
            sync_extend_to_window(
                &win,
                &session,
                &st.queue.effective_layout(&session.layout),
                &st.settings,
            );
            st.extend_session = Some(session);
            win.set_active_dialog(ActiveDialog::Extend);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_extend_slider_changed(move |frac| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(session) = st.extend_session.clone() {
                let mut next = session;
                next.new_size = slider_to_bytes(
                    frac,
                    next.part.size_bytes,
                    next.max_bytes,
                    settings.alignment_bytes,
                );
                let eff = st.queue.effective_layout(&next.layout);
                sync_extend_to_window(&win, &next, &eff, &settings);
                st.extend_session = Some(next);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_extend_size_edited(move |text| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(mut session) = st.extend_session.clone()
                && let Some(bytes) = parse_size_input(text.as_str(), settings.unit_mode)
            {
                session.new_size = bytes;
                let eff = st.queue.effective_layout(&session.layout);
                sync_extend_to_window(&win, &session, &eff, &settings);
                st.extend_session = Some(session);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_extend_add_to_queue(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let Some(session) = st.extend_session.clone() else {
                return;
            };
            let eff = st.queue.effective_layout(&session.layout);
            if let Ok(preview) = evaluate_extend(
                &eff.disk,
                &session.part,
                &eff,
                st.settings.alignment_bytes,
                None,
                session.new_size,
            ) && let Ok(op) =
                build_extend_operation(session.disk_number, &session.part, &preview)
            {
                let cfg = planner_config(&st.settings);
                match st.queue.push_operation(&session.layout, cfg, op) {
                    Ok(()) => {
                        win.set_active_dialog(ActiveDialog::None);
                        refresh_disk_models(&win, &mut st);
                    }
                    Err(err) => win.set_extend_validation_message(err.to_string().into()),
                }
            }
        });
    }

    // Merge Dialog
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_merge(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let Some((base_layout, _idx, target)) = selected_base_and_effective_part(&st) else {
                return;
            };
            let eff = st.queue.effective_layout(&base_layout);
            let mut candidates = Vec::new();
            for item in &eff.items {
                match item {
                    LayoutItem::Unallocated { start, length } => {
                        candidates.push(MergeCandidateMeta {
                            unalloc: Some(UnallocatedRange {
                                start: *start,
                                length: *length,
                            }),
                            part: None,
                            label: "Unallocated".to_owned(),
                            meta: format_size(*length, st.settings.unit_mode),
                            checked: false,
                            disabled: false,
                            disabled_reason: String::new(),
                        })
                    }
                    LayoutItem::Partition(p) if p.start_bytes != target.start_bytes => {
                        let caps = evaluate_partition_capabilities(&eff.disk, p, &eff);
                        let disabled = !caps.can_merge_as_source;
                        let reason = caps
                            .blockers
                            .first()
                            .map(|b| b.code().to_owned())
                            .unwrap_or_default();
                        candidates.push(MergeCandidateMeta {
                            unalloc: None,
                            part: Some(p.clone()),
                            label: part_title(p),
                            meta: format_size(p.size_bytes, st.settings.unit_mode),
                            checked: false,
                            disabled,
                            disabled_reason: reason,
                        });
                    }
                    _ => {}
                }
            }
            let session = MergeSession {
                disk_number: base_layout.disk.number,
                layout: base_layout,
                target,
                candidates,
                folder_override: None,
                auto_extend: false,
            };
            sync_merge_to_window(&win, &session, &eff, &st.settings);
            st.merge_session = Some(session);
            win.set_active_dialog(ActiveDialog::Merge);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_merge_toggle_candidate(move |idx| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(mut session) = st.merge_session.clone() {
                if let Some(c) = session.candidates.get_mut(idx.max(0) as usize)
                    && !c.disabled
                {
                    c.checked = !c.checked;
                }
                let eff = st.queue.effective_layout(&session.layout);
                sync_merge_to_window(&win, &session, &eff, &settings);
                st.merge_session = Some(session);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_merge_folder_edited(move |text| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(mut session) = st.merge_session.clone() {
                session.folder_override = Some(text.to_string());
                let eff = st.queue.effective_layout(&session.layout);
                sync_merge_to_window(&win, &session, &eff, &settings);
                st.merge_session = Some(session);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_merge_auto_extend_toggled(move |enabled| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(mut session) = st.merge_session.clone() {
                session.auto_extend = enabled;
                let eff = st.queue.effective_layout(&session.layout);
                sync_merge_to_window(&win, &session, &eff, &settings);
                st.merge_session = Some(session);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_merge_add_to_queue(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let Some(session) = st.merge_session.clone() else {
                return;
            };
            let eff = st.queue.effective_layout(&session.layout);
            let unallocs: Vec<UnallocatedRange> = session
                .candidates
                .iter()
                .filter(|c| c.checked)
                .filter_map(|c| c.unalloc)
                .collect();
            let src_part = session
                .candidates
                .iter()
                .filter(|c| c.checked)
                .find_map(|c| c.part.clone());
            let cfg = planner_config(&st.settings);
            let preview = evaluate_merge(
                &eff.disk,
                &eff,
                &session.target,
                &unallocs,
                src_part.as_ref(),
                session.folder_override.as_deref(),
                &cfg,
                session.auto_extend,
            );
            if let Ok(op) = build_merge_operation(
                session.disk_number,
                &session.target,
                unallocs,
                src_part.as_ref(),
                &preview,
            ) {
                match st.queue.push_operation(&session.layout, cfg, op) {
                    Ok(()) => {
                        win.set_active_dialog(ActiveDialog::None);
                        refresh_disk_models(&win, &mut st);
                    }
                    Err(err) => win.set_merge_validation_message(err.to_string().into()),
                }
            }
        });
    }

    // Move / Resize Dialog
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_move_resize(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let Some((base_layout, idx, part)) = selected_base_and_effective_part(&st) else {
                return;
            };
            let eff = st.queue.effective_layout(&base_layout);
            let (left, right) = adjacent_unallocated(&eff, idx);
            let min_size = part.used_bytes.unwrap_or(0).min(part.size_bytes);
            let mr_state = MoveResizeState::new(
                &eff.disk,
                &part,
                left,
                right,
                st.settings.alignment_bytes,
                min_size,
            );
            let session = MoveSession {
                disk_number: base_layout.disk.number,
                layout: base_layout,
                part,
                state: mr_state,
            };
            sync_move_to_window(&win, &session, &st.settings);
            st.move_session = Some(session);
            win.set_active_dialog(ActiveDialog::MoveResize);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_move_drag_delta(move |handle_idx, frac| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(session) = &mut st.move_session {
                let handle = match handle_idx {
                    1 => MoveResizeDragHandle::ResizeLeft,
                    2 => MoveResizeDragHandle::ResizeRight,
                    _ => MoveResizeDragHandle::MoveWhole,
                };
                session.state.apply_drag_delta(handle, frac);
                sync_move_to_window(&win, session, &settings);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_move_inputs_edited(move |b, s, a| {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let settings = st.settings.clone();
            if let Some(session) = &mut st.move_session
                && let (Some(bv), Some(sv), Some(av)) = (
                    parse_size_input(b.as_str(), settings.unit_mode),
                    parse_size_input(s.as_str(), settings.unit_mode),
                    parse_size_input(a.as_str(), settings.unit_mode),
                )
            {
                match session.state.apply_three_inputs(bv, sv, av) {
                    Ok(()) => win.set_move_validation_message("".into()),
                    Err(code) => win.set_move_validation_message(code.into()),
                }
                sync_move_to_window(&win, session, &settings);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_move_add_to_queue(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let Some(session) = st.move_session.clone() else {
                return;
            };
            if let Ok(op) =
                build_move_resize_operation(session.disk_number, &session.part, &session.state)
            {
                let cfg = planner_config(&st.settings);
                match st.queue.push_operation(&session.layout, cfg, op) {
                    Ok(()) => {
                        win.set_active_dialog(ActiveDialog::None);
                        refresh_disk_models(&win, &mut st);
                    }
                    Err(err) => win.set_move_validation_message(err.to_string().into()),
                }
            }
        });
    }

    // Apply & Fingerprint Mismatch Dialogs
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_apply(move || {
            let Some(win) = weak.upgrade() else { return };
            let st = state.borrow();
            let Some(plan) = st.queue.compile(compile_options(&st.settings)) else {
                return;
            };
            let summary =
                build_apply_summary(&plan, st.settings.unit_mode, st.queue.pending_count());
            let prim_rows: Vec<ApplyPrimitiveRow> = summary
                .primitives
                .iter()
                .map(|p| ApplyPrimitiveRow {
                    step: p.step.clone().into(),
                    summary: p.summary.clone().into(),
                    tag: p.tag.into(),
                })
                .collect();
            let warnings: Vec<slint::SharedString> =
                summary.warning_codes.iter().map(|c| (*c).into()).collect();
            win.set_apply_operation_count(summary.operation_count as i32);
            win.set_apply_is_preos(summary.is_preos);
            win.set_apply_primitives(ModelRc::new(VecModel::from(prim_rows)));
            win.set_apply_data_moved_label(
                format_size(summary.bytes_moved, st.settings.unit_mode).into(),
            );
            win.set_apply_data_copied_label(
                format_size(summary.bytes_copied, st.settings.unit_mode).into(),
            );
            win.set_apply_estimated_duration_label(
                format_duration_estimate(summary.estimated_duration_secs).into(),
            );
            win.set_apply_active_warnings(ModelRc::new(VecModel::from(warnings)));
            win.set_apply_has_high_risk(summary.has_high_risk);
            win.set_apply_backup_confirmed(false);
            win.set_active_dialog(ActiveDialog::Apply);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_apply_run_plan(move || {
            let Some(win) = weak.upgrade() else { return };
            let st = state.borrow();
            let Some(plan) = st.queue.compile(compile_options(&st.settings)) else {
                return;
            };
            let summary =
                build_apply_summary(&plan, st.settings.unit_mode, st.queue.pending_count());
            if !can_run_plan(&summary, win.get_apply_backup_confirmed()) {
                return;
            }
            if let Some(target_disk) = st.queue.active_disk_number()
                && let Some(live) = st
                    .disks
                    .iter()
                    .find(|d| d.layout.disk.number == target_disk)
                && let Some(FingerprintCheckResult::Mismatched {
                    planned_hex,
                    current_hex,
                    rows,
                }) = st
                    .queue
                    .verify_fingerprint_against(&live.layout, st.settings.unit_mode)
            {
                let diff_items: Vec<FingerprintDiffItem> = rows
                    .into_iter()
                    .map(|r| FingerprintDiffItem {
                        parameter: r.parameter.into(),
                        planned: r.planned.into(),
                        current: r.current.into(),
                        matches: r.matches,
                    })
                    .collect();
                win.set_mismatch_planned_fingerprint(planned_hex.into());
                win.set_mismatch_current_fingerprint(current_hex.into());
                win.set_mismatch_diff_rows(ModelRc::new(VecModel::from(diff_items)));
                win.set_active_dialog(ActiveDialog::FingerprintMismatch);
                return;
            }
            win.set_active_dialog(ActiveDialog::None);
            win.set_status_text("Plan verified (execution engine arrives in M3–M6)".into());
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_mismatch_reload_disk(move || {
            let mut st = state.borrow_mut();
            st.queue.clear();
            let tx = st.worker_tx.clone();
            if let Some(win) = weak.upgrade() {
                win.set_active_dialog(ActiveDialog::None);
                refresh_disk_models(&win, &mut st);
            }
            let _ = tx.send(WorkerCmd::Refresh);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_mismatch_clear_queue(move || {
            let mut st = state.borrow_mut();
            st.queue.clear();
            if let Some(win) = weak.upgrade() {
                win.set_active_dialog(ActiveDialog::None);
                refresh_disk_models(&win, &mut st);
            }
        });
    }
}

fn sync_shrink_to_window(window: &MainWindow, session: &ShrinkSession, settings: &AppSettings) {
    let unit_str = match settings.unit_mode {
        UnitMode::Binary => "GiB",
        UnitMode::Decimal => "GB",
    };
    window.set_shrink_partition_title(part_title(&session.part).into());
    window.set_shrink_initial_summary(
        format!(
            "{} / {}",
            format_size(session.part.used_bytes.unwrap_or(0), settings.unit_mode),
            format_size(session.part.size_bytes, settings.unit_mode)
        )
        .into(),
    );
    window.set_shrink_unit_label(unit_str.into());
    window.set_shrink_alignment_label(
        format_size(settings.alignment_bytes, settings.unit_mode).into(),
    );
    window.set_shrink_placement_index(match session.placement {
        SpacePlacement::Right => 0,
        SpacePlacement::Left => 1,
        SpacePlacement::Split => 2,
    });
    if let Ok(preview) = evaluate_shrink(
        &session.part,
        &ShrinkEstimateInput::default(),
        settings.alignment_bytes,
        session.new_size,
        session.placement,
        session.split_before,
    ) {
        let min_b = preview.bounds.min_preos_bytes;
        window.set_shrink_slider_value(bytes_to_slider(
            preview.new_size_bytes,
            min_b,
            session.part.size_bytes,
        ));
        window.set_shrink_new_size_text(
            format_size(preview.new_size_bytes, settings.unit_mode)
                .trim_end_matches(unit_str)
                .trim()
                .into(),
        );
        window.set_shrink_min_online_label(
            format_size(preview.bounds.min_online_bytes, settings.unit_mode).into(),
        );
        window.set_shrink_min_preos_label(
            format_size(preview.bounds.min_preos_bytes, settings.unit_mode).into(),
        );
        window.set_shrink_split_before_text(
            format_size(preview.space_before_bytes, settings.unit_mode).into(),
        );
        window.set_shrink_split_after_text(
            format_size(preview.space_after_bytes, settings.unit_mode).into(),
        );
        window.set_shrink_requires_preos(preview.requires_preos);
        window.set_shrink_is_fallback_estimate(preview.is_fallback_estimate);
        window.set_shrink_can_submit(preview.validation_error.is_none());
        window.set_shrink_validation_message(preview.validation_error.unwrap_or("").into());
    }
}

fn sync_extend_to_window(
    window: &MainWindow,
    session: &ExtendSession,
    eff: &DiskLayout,
    settings: &AppSettings,
) {
    let unit_str = match settings.unit_mode {
        UnitMode::Binary => "GiB",
        UnitMode::Decimal => "GB",
    };
    window.set_extend_partition_title(part_title(&session.part).into());
    window.set_extend_unit_label(unit_str.into());
    if let Ok(preview) = evaluate_extend(
        &eff.disk,
        &session.part,
        eff,
        settings.alignment_bytes,
        None,
        session.new_size,
    ) {
        window.set_extend_slider_value(bytes_to_slider(
            preview.new_size_bytes,
            session.part.size_bytes,
            preview.max_reachable_bytes,
        ));
        window.set_extend_new_size_text(
            format_size(preview.new_size_bytes, settings.unit_mode)
                .trim_end_matches(unit_str)
                .trim()
                .into(),
        );
        window.set_extend_max_reachable_label(
            format_size(preview.max_reachable_bytes, settings.unit_mode).into(),
        );
        window.set_extend_is_mbr(preview.is_mbr);
        window.set_extend_warns_active_recovery(preview.warns_active_recovery);
        window.set_extend_warns_esp(preview.warns_esp);
        window.set_extend_warns_system_or_boot(preview.warns_system_or_boot);
        window.set_extend_has_non_adjacent_source(preview.has_non_adjacent_source);
        window.set_extend_can_submit(preview.validation_error.is_none());
        window.set_extend_validation_message(preview.validation_error.unwrap_or("").into());
        let rows: Vec<ExtendBarrierRow> = preview
            .barriers
            .iter()
            .map(|b| ExtendBarrierRow {
                description: format!(
                    "{} ({} · +{})",
                    b.label,
                    b.fs_label,
                    format_size(b.shift_bytes, settings.unit_mode)
                )
                .into(),
                non_ntfs: b.is_non_ntfs,
            })
            .collect();
        window.set_extend_barriers(ModelRc::new(VecModel::from(rows)));
    }
}

fn sync_merge_to_window(
    window: &MainWindow,
    session: &MergeSession,
    eff: &DiskLayout,
    settings: &AppSettings,
) {
    let cfg = planner_config(settings);
    let unallocs: Vec<UnallocatedRange> = session
        .candidates
        .iter()
        .filter(|c| c.checked)
        .filter_map(|c| c.unalloc)
        .collect();
    let src = session
        .candidates
        .iter()
        .filter(|c| c.checked)
        .find_map(|c| c.part.as_ref());
    let preview = evaluate_merge(
        &eff.disk,
        eff,
        &session.target,
        &unallocs,
        src,
        session.folder_override.as_deref(),
        &cfg,
        session.auto_extend,
    );
    let rows: Vec<MergeCandidateRow> = session
        .candidates
        .iter()
        .map(|c| MergeCandidateRow {
            label: c.label.clone().into(),
            meta: c.meta.clone().into(),
            checked: c.checked,
            disabled: c.disabled,
            disabled_reason: c.disabled_reason.clone().into(),
        })
        .collect();
    window.set_merge_target_summary(
        format!(
            "{} · {}",
            part_title(&session.target),
            format_size(session.target.size_bytes, settings.unit_mode)
        )
        .into(),
    );
    window.set_merge_candidates(ModelRc::new(VecModel::from(rows)));
    window.set_merge_space_ok(preview.shortfall_bytes == 0 || preview.auto_extend_bytes > 0);
    window.set_merge_can_auto_extend(preview.can_auto_extend_target);
    window.set_merge_auto_extend_enabled(session.auto_extend);
    window.set_merge_folder_name(preview.folder_name.into());
    window.set_merge_final_preview_label(
        format_size(preview.final_target_size_bytes, settings.unit_mode).into(),
    );
    window.set_merge_transfer_estimate_label(
        format!(
            "copy {} · move {}",
            format_size(preview.estimated_copy_bytes, settings.unit_mode),
            format_size(preview.estimated_move_bytes, settings.unit_mode)
        )
        .into(),
    );
    window.set_merge_can_submit(preview.can_submit);
    window.set_merge_validation_message(preview.validation_error.unwrap_or("").into());
}

fn sync_move_to_window(window: &MainWindow, session: &MoveSession, settings: &AppSettings) {
    let unit_str = match settings.unit_mode {
        UnitMode::Binary => "GiB",
        UnitMode::Decimal => "GB",
    };
    window.set_move_partition_title(part_title(&session.part).into());
    window.set_move_unit_label(unit_str.into());
    window.set_move_is_non_ntfs(session.state.is_non_ntfs);
    window.set_move_is_winre_recovery(session.state.is_winre_recovery);
    window.set_move_before_text(
        format_size(session.state.space_before_bytes, settings.unit_mode).into(),
    );
    window.set_move_size_text(format_size(session.state.size_bytes, settings.unit_mode).into());
    window.set_move_after_text(
        format_size(session.state.space_after_bytes, settings.unit_mode).into(),
    );
    window.set_move_can_submit(session.state.has_change());
}

fn refresh_disk_models(window: &MainWindow, st: &mut AppState) {
    let cards = build_disk_cards(&st.disks, st.settings.unit_mode);
    let card_items: Vec<DiskCardItem> = cards
        .into_iter()
        .map(|c| DiskCardItem {
            disk_number: c.disk_number as i32,
            model: c.model.into(),
            meta: format!("{} · {} · {}", c.bus_label, c.style_label, c.sector_label).into(),
            capacity: c.capacity_label.into(),
            status_badge: c.status_badge.into(),
            blocked: c.blocker_kind != DiskBlockerKind::None,
        })
        .collect();
    window.set_disks(ModelRc::new(VecModel::from(card_items)));

    if let Some(disk_idx) = st.selected_disk
        && let Some(entry) = st.disks.get(disk_idx)
    {
        window.set_selected_disk_index(disk_idx as i32);
        let blocker_code = match detect_disk_blocker(&entry.layout) {
            DiskBlockerKind::None => 0,
            DiskBlockerKind::BitLocker => 1,
            DiskBlockerKind::Offline => 2,
            DiskBlockerKind::ReadOnly => 3,
            DiskBlockerKind::Dynamic => 4,
            DiskBlockerKind::StorageSpaces => 5,
        };
        window.set_selected_disk_blocker_kind(blocker_code);

        let (views, badges, has_preview, deleted) = st
            .queue
            .build_preview_items(&entry.layout, st.settings.unit_mode);
        let items: Vec<LayoutBlockItem> = views
            .iter()
            .zip(badges.iter())
            .map(|(v, &badge)| LayoutBlockItem {
                item_index: v.item_index as i32,
                is_unallocated: v.is_unallocated,
                mount_path: v.mount_path.clone().into(),
                label: v.label.clone().into(),
                fs_label: v.fs_label.clone().into(),
                capacity: v.capacity_label.clone().into(),
                used_label: v.used_label.clone().into(),
                free_label: v.free_label.clone().into(),
                scheme: v.scheme_label.into(),
                offset_range: v.offset_range_label.clone().into(),
                flags: v.flags_label.clone().into(),
                used_ratio: v.used_ratio,
                weight: v.weight,
                tone_index: v.tone_index,
                status_icon: v.status_icon.into(),
                status_text: v.status_text.into(),
                tooltip_reason: v.tooltip_reason.clone().into(),
                blocked: v.blocked,
                blocker_hint: v.blocker_hint.clone().into(),
                change_badge: badge.into(),
            })
            .collect();
        st.current_layout_views = views;
        window.set_has_virtual_preview(has_preview);
        window.set_deleted_partitions_note(deleted.join(", ").into());
        window.set_layout_items(ModelRc::new(VecModel::from(items)));
    } else {
        window.set_selected_disk_index(-1);
        window.set_selected_disk_blocker_kind(0);
        window.set_has_virtual_preview(false);
        window.set_deleted_partitions_note("".into());
        st.current_layout_views.clear();
        window.set_layout_items(ModelRc::new(VecModel::from(Vec::new())));
    }

    // Sync pending queue panel + Toolbar Apply/Undo/Redo states
    let (pending_views, mode) = st
        .queue
        .build_pending_views(st.settings.unit_mode, compile_options(&st.settings));
    let pending_items: Vec<PendingOpCardItem> = pending_views
        .into_iter()
        .map(|p| PendingOpCardItem {
            index: p.index as i32,
            summary: p.summary.into(),
            detail: p.detail.into(),
            mode_badge: p.mode_badge.into(),
            invalid: p.invalid,
        })
        .collect();
    let count = st.queue.pending_count();
    window.set_pending_ops(ModelRc::new(VecModel::from(pending_items)));
    window.set_pending_count(count as i32);
    window.set_pending_is_preos(mode == Some(ExecutionMode::PreOs));
    window.set_can_undo(st.queue.can_undo());
    window.set_can_redo(st.queue.can_redo());
    window.set_can_apply(count > 0 && !st.queue.has_invalid());

    sync_selection_and_toolbar(window, st);
}

fn sync_selection_and_toolbar(window: &MainWindow, st: &AppState) {
    if let Some(idx) = st.selected_item
        && let Some(view) = st.current_layout_views.get(idx)
    {
        window.set_selected_item_index(idx as i32);
        window.set_sel_can_shrink(view.can_shrink);
        window.set_sel_can_extend(view.can_extend);
        window.set_sel_can_merge(view.can_merge);
        window.set_sel_can_move(view.can_move);
    } else {
        window.set_selected_item_index(-1);
        window.set_sel_can_shrink(false);
        window.set_sel_can_extend(false);
        window.set_sel_can_merge(false);
        window.set_sel_can_move(false);
    }
}

fn sync_unit_and_align_labels(window: &MainWindow, settings: &AppSettings) {
    let unit_label = match settings.unit_mode {
        UnitMode::Binary => "GiB / MiB",
        UnitMode::Decimal => "GB / MB",
    };
    window.set_unit_mode_label(unit_label.into());
    window.set_alignment_label(format!("{} MiB", settings.alignment_bytes / MIB).into());
}

fn wire_language_and_links(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_select_language(move |lang| {
            let (pref, code) = match lang.as_str() {
                "id" => (Language::Id, "id"),
                _ => (Language::En, "en"),
            };
            apply_translation(code);
            let mut st = state.borrow_mut();
            st.settings.language = pref;
            if let Some(p) = &st.paths
                && let Err(err) = st.settings.save(&p.settings_path())
            {
                tracing::warn!(error = %err, "failed to persist language preference");
            }
            if let Some(win) = weak.upgrade() {
                win.set_current_language(code.into());
                win.set_settings_language_index(language_to_index(pref));
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_open_repo(move || {
            let failed = open::that_detached(GITHUB_REPO_URL).is_err();
            if let Some(win) = weak.upgrade() {
                win.set_open_url_failed(failed);
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_open_issues(move || {
            let failed = pm_engine::open_issue_url(GITHUB_ISSUES_URL).is_err();
            if let Some(win) = weak.upgrade() {
                win.set_open_url_failed(failed);
            }
        });
    }
}

fn wire_settings_dialog(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_settings(move || {
            if let Some(win) = weak.upgrade() {
                let st = state.borrow();
                sync_settings_to_window(&win, &st.settings);
                win.set_settings_feedback(SettingsFeedback::Idle);
                win.set_active_dialog(ActiveDialog::Settings);
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_save_settings(move || {
            let Some(win) = weak.upgrade() else { return };
            let draft = SettingsDraft {
                language_index: win.get_settings_language_index(),
                unit_mode_index: win.get_settings_unit_mode_index(),
                alignment_index: win.get_settings_alignment_index(),
                move_chunk_index: win.get_settings_move_chunk_index(),
                merge_hash_index: win.get_settings_merge_hash_index(),
                merge_margin_percent: win.get_settings_merge_margin_percent().to_string(),
                merge_margin_min_gib: win.get_settings_merge_margin_min_gib().to_string(),
                staging_dir_override: win.get_settings_staging_dir_override().to_string(),
                verify_move_readback: win.get_settings_verify_move_readback(),
                run_online_first: win.get_settings_run_online_first(),
            };

            let mut st = state.borrow_mut();
            let next = match apply_settings_draft(&st.settings, &draft) {
                Ok(updated) => updated,
                Err(_) => {
                    win.set_settings_feedback(SettingsFeedback::InvalidMargin);
                    return;
                }
            };

            if let Some(p) = &st.paths
                && let Err(err) = next.save(&p.settings_path())
            {
                tracing::warn!(error = %err, "failed to save settings");
                win.set_settings_feedback(SettingsFeedback::SaveFailed);
                return;
            }

            st.settings = next;
            let os_locale = sys_locale::get_locale();
            let active_lang = resolve_language(st.settings.language, os_locale.as_deref());
            apply_translation(active_lang);
            win.set_current_language(active_lang.into());
            sync_unit_and_align_labels(&win, &st.settings);
            refresh_disk_models(&win, &mut st);
            win.set_settings_feedback(SettingsFeedback::Saved);
        });
    }
}

fn wire_logs_dialog(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_logs(move || {
            if let Some(win) = weak.upgrade() {
                let filter_idx = win.get_logs_filter_index();
                let text = format_logs_snapshot(state.borrow().log_buffer.as_ref(), filter_idx);
                win.set_logs_text(text.into());
                win.set_logs_feedback(LogsFeedback::Idle);
                win.set_active_dialog(ActiveDialog::Logs);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_logs_filter_changed(move |idx| {
            if let Some(win) = weak.upgrade() {
                win.set_logs_filter_index(idx);
                let text = format_logs_snapshot(state.borrow().log_buffer.as_ref(), idx);
                win.set_logs_text(text.into());
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_logs_folder(move || {
            let result = state
                .borrow()
                .paths
                .as_ref()
                .ok_or(())
                .and_then(|p| open::that_detached(&p.logs_dir).map_err(|_| ()));
            if let Some(win) = weak.upgrade()
                && result.is_err()
            {
                win.set_logs_feedback(LogsFeedback::Failed);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_copy_logs(move || {
            let Some(win) = weak.upgrade() else { return };
            let status = match copy_to_clipboard(win.get_logs_text().as_str()) {
                Ok(()) => LogsFeedback::Copied,
                Err(_) => LogsFeedback::Failed,
            };
            win.set_logs_feedback(status);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_export_diagnostics(move || {
            let Some(win) = weak.upgrade() else { return };
            let paths = state.borrow().paths.clone();
            match export_diagnostics_to_root(paths.as_ref()) {
                Ok(out_path) => {
                    win.set_logs_export_path(out_path.into());
                    win.set_logs_feedback(LogsFeedback::Exported);
                }
                Err(()) => win.set_logs_feedback(LogsFeedback::Failed),
            }
        });
    }
}

fn wire_crash_report_dialog(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_bug_report(move || {
            if let Some(win) = weak.upgrade() {
                let mut st = state.borrow_mut();
                if st.pending_crash_file.is_none() {
                    st.active_report = default_issue_report(ReportKind::Bug);
                    win.set_crash_is_crash(false);
                    win.set_crash_from_previous_session(false);
                } else {
                    win.set_crash_is_crash(st.active_report.kind == ReportKind::Crash);
                    win.set_crash_from_previous_session(true);
                }
                win.set_crash_markdown_preview(st.active_report.to_markdown().into());
                win.set_crash_feedback(CrashFeedback::Idle);
                win.set_active_dialog(ActiveDialog::CrashReport);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_kind_changed(move |is_crash| {
            let mut st = state.borrow_mut();
            st.active_report.kind = if is_crash {
                ReportKind::Crash
            } else {
                ReportKind::Bug
            };
            if let Some(win) = weak.upgrade() {
                win.set_crash_is_crash(is_crash);
                win.set_crash_markdown_preview(st.active_report.to_markdown().into());
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_export_zip(move || {
            let Some(win) = weak.upgrade() else { return };
            let paths = state.borrow().paths.clone();
            match export_diagnostics_to_root(paths.as_ref()) {
                Ok(out_path) => {
                    win.set_crash_export_path(out_path.into());
                    win.set_crash_feedback(CrashFeedback::Exported);
                }
                Err(()) => win.set_crash_feedback(CrashFeedback::Failed),
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_copy_markdown(move || {
            let Some(win) = weak.upgrade() else { return };
            let md = state.borrow().active_report.to_markdown();
            let status = match copy_to_clipboard(&md) {
                Ok(()) => CrashFeedback::Copied,
                Err(_) => CrashFeedback::Failed,
            };
            win.set_crash_feedback(status);
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_submit_github(move || {
            let url = state.borrow().active_report.build_github_issue_url();
            if pm_engine::open_issue_url(&url).is_err()
                && let Some(win) = weak.upgrade()
            {
                win.set_crash_feedback(CrashFeedback::Failed);
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_dismissed(move || {
            let mut st = state.borrow_mut();
            let pending = st.pending_crash_file.take();
            if let (Some(paths), Some(file_name)) = (st.paths.as_ref(), pending) {
                let _ = crash_watch::acknowledge_crash_report(paths, &file_name);
            }
            if let Some(win) = weak.upgrade() {
                win.set_crash_from_previous_session(false);
                win.set_active_dialog(ActiveDialog::None);
            }
        });
    }
}

fn wire_licenses_dialog(window: &MainWindow) {
    let weak = window.as_weak();
    window.on_copy_licenses(move || {
        let status = match copy_to_clipboard(&format_licenses_clipboard_text()) {
            Ok(()) => CopyStatus::Copied,
            Err(_) => CopyStatus::Failed,
        };
        if let Some(win) = weak.upgrade() {
            win.set_license_copy_status(status);
        }
    });
}

fn sync_settings_to_window(window: &MainWindow, settings: &AppSettings) {
    window.set_settings_language_index(language_to_index(settings.language));
    window.set_settings_unit_mode_index(unit_mode_to_index(settings.unit_mode));
    window.set_settings_alignment_index(alignment_to_index(settings.alignment_bytes));
    window.set_settings_move_chunk_index(move_chunk_to_index(settings.move_chunk_bytes));
    window.set_settings_merge_hash_index(merge_hash_to_index(settings.merge_hash_mode));
    window.set_settings_merge_margin_percent(settings.merge_margin_percent.to_string().into());
    window.set_settings_merge_margin_min_gib(
        (settings.merge_margin_min_bytes / GIB).to_string().into(),
    );
    window.set_settings_staging_dir_override(
        settings
            .staging_dir_override
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
            .into(),
    );
    window.set_settings_verify_move_readback(settings.verify_move_readback);
    window.set_settings_run_online_first(settings.run_online_first);
}

fn format_logs_snapshot(buffer: Option<&LogRingBuffer>, filter_index: i32) -> String {
    let Some(buf) = buffer else {
        return String::new();
    };
    let entries = match filter_index {
        1 => buf.entries_at_least(LogLevel::Info),
        2 => buf.entries_at_least(LogLevel::Warn),
        3 => buf.entries_at_least(LogLevel::Error),
        _ => buf.entries(),
    };
    entries
        .into_iter()
        .map(|entry| entry.format_line())
        .collect::<Vec<_>>()
        .join("\n")
}

fn export_diagnostics_to_root(paths: Option<&AppPaths>) -> Result<String, ()> {
    let Some(paths) = paths else {
        return Err(());
    };
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let output_path = paths
        .crash_reports_dir
        .join(format!("crabbypart-diagnostics-{secs}.zip"));
    let layout_snapshot = serde_json::json!({ "disks": [] });
    pm_engine::export_diagnostics_zip(paths, &layout_snapshot, &output_path).map_err(|err| {
        tracing::warn!(error = %err, "failed to export diagnostics zip");
    })?;
    Ok(output_path.display().to_string())
}

fn default_issue_report(kind: ReportKind) -> IssueReport {
    IssueReport::new(
        kind,
        "Bug report from CrabbyPart",
        "Please describe what happened and steps to reproduce.",
        None,
        IssueContext::default(),
    )
}

fn apply_translation(lang_code: &str) {
    if let Err(err) = slint::select_bundled_translation(lang_code) {
        tracing::warn!(lang = lang_code, error = ?err, "failed to select bundled translation");
    }
}

fn copy_to_clipboard(text: &str) -> Result<(), arboard::Error> {
    let mut clipboard = arboard::Clipboard::new()?;
    clipboard.set_text(text)
}

fn format_licenses_clipboard_text() -> String {
    [
        "CrabbyPart — Third-Party Licenses (cargo-deny verified)",
        "",
        "- slint (GUI framework): LicenseRef-Slint-Royalty-free-2.0 (Attribution: Made with Slint)",
        "- windows (Win32 API bindings): MIT OR Apache-2.0",
        "- wmi (Storage Management WMI): MIT OR Apache-2.0",
        "- gptman / mbrman (read-only): MIT",
        "- blake3 (hash verification): CC0-1.0 OR Apache-2.0",
        "- serde / thiserror / tracing: MIT OR Apache-2.0",
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licenses_clipboard_text_lists_required_crates_and_attribution() {
        let text = format_licenses_clipboard_text();
        for needle in [
            "slint",
            "Made with Slint",
            "windows",
            "wmi",
            "gptman",
            "mbrman",
            "blake3",
            "serde",
            "thiserror",
            "tracing",
        ] {
            assert!(text.contains(needle), "missing {needle} in clipboard text");
        }
    }

    #[test]
    fn format_logs_snapshot_filters_by_level_index() {
        let buf = LogRingBuffer::new(8);
        for (level, msg) in [
            (LogLevel::Debug, "dbg"),
            (LogLevel::Info, "inf"),
            (LogLevel::Warn, "wrn"),
            (LogLevel::Error, "err"),
        ] {
            buf.push(pm_engine::LogEntry {
                timestamp: "2026-12-25T00:00:00.000Z".to_owned(),
                level,
                target: "pm_gui".to_owned(),
                message: msg.to_owned(),
                fields: Vec::new(),
            });
        }
        assert!(format_logs_snapshot(Some(&buf), 0).contains("dbg"));
        assert!(!format_logs_snapshot(Some(&buf), 1).contains("dbg"));
        assert!(format_logs_snapshot(Some(&buf), 1).contains("inf"));
        assert!(!format_logs_snapshot(Some(&buf), 2).contains("inf"));
        assert!(format_logs_snapshot(Some(&buf), 2).contains("wrn"));
        assert!(!format_logs_snapshot(Some(&buf), 3).contains("wrn"));
        assert!(format_logs_snapshot(Some(&buf), 3).contains("err"));
    }
}
