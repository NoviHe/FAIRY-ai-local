use std::{
    collections::HashSet,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use fairy_memory::{MemoryStore, Reminder, format_wib_datetime, parse_wib_datetime};
use fairy_platform::SystemStatus;
use gpui::{App, Context, FocusHandle, PathPromptOptions, Role, Window, div, prelude::*};

use crate::{Desktop, memory_panel::project_database};

const POLL: Duration = Duration::from_secs(15);
const PRESSURE_COOLDOWN: Duration = Duration::from_secs(600);
const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

pub(super) struct ReminderPanel {
    pub(super) open: bool,
    nav: FocusHandle,
    ocr_focus: FocusHandle,
    rows: Vec<Reminder>,
    due_count: usize,
    busy: bool,
    ocr_busy: bool,
    ocr_text: Option<String>,
    scheduler_error: Option<String>,
    telemetry: Option<SystemStatus>,
    #[cfg(windows)]
    engine_inventory: Option<fairy_inference::EngineInventory>,
    #[cfg(windows)]
    install_preview: bool,
    #[cfg(windows)]
    install_preview_focus: FocusHandle,
    #[cfg(windows)]
    install_action_focus: FocusHandle,
    #[cfg(windows)]
    install_approval: Option<Instant>,
    #[cfg(windows)]
    install_busy: bool,
    #[cfg(windows)]
    profile_preview: Option<fairy_inference::ContextProfile>,
    #[cfg(windows)]
    profile_busy: bool,
    #[cfg(windows)]
    profile_foci: [FocusHandle; 3],
    #[cfg(windows)]
    model_candidates: Option<Vec<fairy_inference::ModelCandidate>>,
    #[cfg(windows)]
    model_preview: Option<fairy_inference::ModelSelection>,
    #[cfg(windows)]
    model_foci: [FocusHandle; 3],
    #[cfg(windows)]
    engine_control_focus: FocusHandle,
    #[cfg(windows)]
    restore_profile_focus: FocusHandle,
    #[cfg(windows)]
    version_list_open: bool,
    #[cfg(windows)]
    version_list_focus: FocusHandle,
    #[cfg(windows)]
    version_preview: Option<fairy_inference::EngineVersion>,
    #[cfg(windows)]
    version_foci: [FocusHandle; 2],
    #[cfg(windows)]
    engine_loading: bool,
    #[cfg(windows)]
    engine_stopping: bool,
    last_pressure: Option<Instant>,
    pressure: Option<String>,
}

impl ReminderPanel {
    pub(super) fn engine_focus_order(&self, engine_controls_visible: bool) -> Vec<&FocusHandle> {
        let mut result = self.focus_order(&self.nav, &self.nav, engine_controls_visible);
        result.retain(|focus| *focus != &self.nav && *focus != &self.ocr_focus);
        result
    }
    pub(super) fn telemetry(&self) -> Option<&SystemStatus> {
        self.telemetry.as_ref()
    }
    pub(super) fn new(cx: &App) -> Self {
        Self {
            open: false,
            nav: cx.focus_handle(),
            ocr_focus: cx.focus_handle(),
            rows: Vec::new(),
            due_count: 0,
            busy: false,
            ocr_busy: false,
            ocr_text: None,
            scheduler_error: None,
            telemetry: None,
            #[cfg(windows)]
            engine_inventory: None,
            #[cfg(windows)]
            install_preview: false,
            #[cfg(windows)]
            install_preview_focus: cx.focus_handle(),
            #[cfg(windows)]
            install_action_focus: cx.focus_handle(),
            #[cfg(windows)]
            install_approval: None,
            #[cfg(windows)]
            install_busy: false,
            #[cfg(windows)]
            profile_preview: None,
            #[cfg(windows)]
            profile_busy: false,
            #[cfg(windows)]
            profile_foci: std::array::from_fn(|_| cx.focus_handle()),
            #[cfg(windows)]
            model_candidates: None,
            #[cfg(windows)]
            model_preview: None,
            #[cfg(windows)]
            model_foci: std::array::from_fn(|_| cx.focus_handle()),
            #[cfg(windows)]
            engine_control_focus: cx.focus_handle(),
            #[cfg(windows)]
            restore_profile_focus: cx.focus_handle(),
            #[cfg(windows)]
            version_list_open: false,
            #[cfg(windows)]
            version_list_focus: cx.focus_handle(),
            #[cfg(windows)]
            version_preview: None,
            #[cfg(windows)]
            version_foci: std::array::from_fn(|_| cx.focus_handle()),
            #[cfg(windows)]
            engine_loading: false,
            #[cfg(windows)]
            engine_stopping: false,
            last_pressure: None,
            pressure: None,
        }
    }

    pub(super) fn nav_focus(&self) -> &FocusHandle {
        &self.nav
    }

    pub(super) fn working(&self) -> bool {
        #[cfg(windows)]
        if self.install_busy || self.profile_busy || self.engine_loading || self.engine_stopping {
            return true;
        }
        self.busy || self.ocr_busy
    }

    #[cfg(windows)]
    pub(super) fn engine_transitioning(&self) -> bool {
        self.engine_loading || self.engine_stopping
    }

    pub(super) fn focus_order<'a>(
        &'a self,
        input: &'a FocusHandle,
        add: &'a FocusHandle,
        _engine_controls_visible: bool,
    ) -> Vec<&'a FocusHandle> {
        let mut controls = vec![
            &self.nav,
            &self.ocr_focus,
            #[cfg(windows)]
            &self.install_preview_focus,
        ];
        #[cfg(windows)]
        if self.install_action_available() {
            controls.push(&self.install_action_focus);
        }
        #[cfg(windows)]
        if _engine_controls_visible {
            controls.push(&self.engine_control_focus);
        }
        #[cfg(windows)]
        if self.rollback_profile().is_some() {
            controls.push(&self.restore_profile_focus);
        }
        #[cfg(windows)]
        controls.push(&self.version_list_focus);
        #[cfg(windows)]
        if self.version_list_open {
            controls.push(&self.version_foci[0]);
            if self.version_preview.is_some() {
                controls.push(&self.version_foci[1]);
            }
        }
        #[cfg(windows)]
        if !self.profile_busy {
            controls.extend([&self.profile_foci[0], &self.profile_foci[1]]);
            if self.profile_preview.is_some() {
                controls.push(&self.profile_foci[2]);
            }
            controls.push(&self.model_foci[0]);
            if self.model_candidates.as_ref().is_some_and(|rows| {
                rows.iter().any(|row| {
                    matches!(
                        row.compatibility,
                        fairy_inference::ModelCompatibility::Pinned(_)
                    )
                })
            }) {
                controls.push(&self.model_foci[1]);
            }
            if self.model_preview.is_some() {
                controls.push(&self.model_foci[2]);
            }
        }
        controls.extend([input, add]);
        controls
    }

    #[cfg(windows)]
    fn install_action_available(&self) -> bool {
        self.install_preview
            && !self.install_busy
            && self
                .engine_inventory
                .as_ref()
                .is_some_and(|inventory| inventory.install_available)
    }

    #[cfg(windows)]
    fn rollback_profile(&self) -> Option<&fairy_inference::KnownGoodProfile> {
        if self.working() {
            return None;
        }
        self.engine_inventory
            .as_ref()
            .filter(|inventory| inventory.engine_present)?
            .known_good
            .as_ref()
            .ok()?
            .as_ref()
    }

    fn update_telemetry(&mut self, metrics: SystemStatus) {
        let mut resources = Vec::new();
        if metrics
            .memory_available_bytes
            .is_some_and(|bytes| bytes < 3 * GIB)
        {
            resources.push("RAM");
        }
        if metrics
            .disk_available_bytes
            .is_some_and(|bytes| bytes < 15 * GIB)
        {
            resources.push("disk");
        }
        if metrics
            .gpu_memory_total_bytes
            .zip(metrics.gpu_memory_used_bytes)
            .is_some_and(|(total, used)| total.saturating_sub(used) < 768 * MIB)
        {
            resources.push("VRAM");
        }
        if resources.is_empty() {
            self.pressure = None;
        } else if self
            .last_pressure
            .is_none_or(|last| last.elapsed() >= PRESSURE_COOLDOWN)
        {
            self.last_pressure = Some(Instant::now());
            self.pressure = Some(format!("Ruang tersedia rendah: {}.", resources.join(", ")));
        }
        self.telemetry = Some(metrics);
    }
}

fn now_utc() -> Result<i64, fairy_memory::Error> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| fairy_memory::Error::Invalid("Jam sistem tidak valid."))?;
    i64::try_from(elapsed.as_secs())
        .map_err(|_| fairy_memory::Error::Invalid("Jam sistem di luar jangkauan."))
}

fn reminder_tick() -> Result<(Vec<Reminder>, usize), fairy_memory::Error> {
    let mut db = MemoryStore::open(&project_database()?)?;
    let mut rows = db.list_reminders()?;
    let due = db.claim_due_reminders(now_utc()?)?;
    if !due.is_empty() {
        let due_ids: HashSet<_> = due.iter().map(|item| item.id).collect();
        for row in &mut rows {
            if due_ids.contains(&row.id) {
                row.delivered = true;
            }
        }
        rows.sort_by_key(|row| (row.delivered, row.due_utc, row.id));
    }
    Ok((rows, due.len()))
}

fn control(
    id: &'static str,
    label: String,
    focus: &FocusHandle,
    _window: &Window,
) -> gpui_kit::component::button::Button {
    crate::kit_button(id, label.to_owned(), focus)
}

impl Desktop {
    #[cfg(windows)]
    pub(super) fn recover_failed_candidate(&mut self, cx: &mut Context<Self>) {
        use fairy_inference::{EngineVersion, InferenceError};
        if self.engine_version != EngineVersion::Candidate {
            return;
        }
        let Some(error) = self
            .warm_session
            .as_ref()
            .and_then(|session| session.failure())
        else {
            return;
        };
        if matches!(
            error,
            InferenceError::ManagedEnginePaused
                | InferenceError::Busy
                | InferenceError::ResourcePressure
                | InferenceError::InsufficientVram(_)
        ) {
            return;
        }
        self.engine_version = EngineVersion::Baseline;
        self.reminders.version_preview = None;
        self.status = format!("Engine b13359 gagal. Pilihan dipulihkan ke b13335. {error}");
        cx.notify();
    }

    #[cfg(windows)]
    fn toggle_owned_engine(&mut self, cx: &mut Context<Self>) {
        if self.reminders.engine_stopping || self.pending.is_some() || self.voice.active() {
            return;
        }
        if let Some(session) = self
            .warm_session
            .take()
            .filter(|session| !session.is_closed())
        {
            self.reminders.engine_loading = false;
            self.reminders.engine_stopping = true;
            self.status = "Melepas model milik FAIRY…".into();
            cx.spawn(async move |view, cx| {
                let result = session.finish().await;
                let _ = view.update(cx, |view, cx| {
                    view.reminders.engine_stopping = false;
                    view.status = result.map_or_else(
                        |error| error.to_string(),
                        |()| "Engine lokal dilepas dan slot siap.".into(),
                    );
                    cx.notify();
                });
            })
            .detach();
        } else {
            if self.backend != crate::DesktopBackend::LlamaCpp
                || self.reminders.working()
                || !self.admit(fairy_core::WorkClass::Heavy, cx)
            {
                return;
            }
            self.preload_engine_version(self.engine_version, cx);
        }
        cx.notify();
    }

    #[cfg(windows)]
    fn preload_engine_version(
        &mut self,
        version: fairy_inference::EngineVersion,
        cx: &mut Context<Self>,
    ) {
        let switching = version != self.engine_version;
        let session = fairy_inference::launch().and_then(|worker| {
            worker.preload_llama_session(self.context_profile, self.model_selection, version)
        });
        match session {
            Ok((session, ready)) => {
                self.warm_session = Some(session);
                self.reminders.engine_loading = true;
                self.status = "Memuat model lokal…".into();
                cx.spawn(async move |view, cx| {
                    let result = ready
                        .await
                        .unwrap_or(Err(fairy_inference::InferenceError::Worker));
                    let _ = view.update(cx, |view, cx| {
                        if view.reminders.engine_loading {
                            view.reminders.engine_loading = false;
                            view.status = match result {
                                Ok(elapsed) => {
                                    view.engine_version = version;
                                    if switching {
                                        format!(
                                            "Engine {} aktif. Model siap dalam {:.1} detik.",
                                            version.label(),
                                            elapsed.as_secs_f64()
                                        )
                                    } else {
                                        format!(
                                            "Model siap dalam {:.1} detik.",
                                            elapsed.as_secs_f64()
                                        )
                                    }
                                }
                                Err(error) if switching => format!(
                                    "Aktivasi {} gagal. Pilihan tetap {}. {error}",
                                    version.label(),
                                    view.engine_version.label()
                                ),
                                Err(error) => error.to_string(),
                            };
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Err(error) => self.status = error.to_string(),
        }
        cx.notify();
    }
    #[cfg(windows)]
    fn list_models(&mut self, cx: &mut Context<Self>) {
        if self.reminders.working() {
            return;
        }
        if self.reminders.model_candidates.take().is_some() {
            self.reminders.model_preview = None;
            cx.notify();
            return;
        }
        self.reminders.profile_busy = true;
        let worker = cx.background_executor().spawn(async {
            let workspace = fairy_platform::workspace_root()
                .map_err(|_| fairy_inference::InferenceError::Worker)?;
            fairy_inference::model_candidates(
                workspace
                    .parent()
                    .ok_or(fairy_inference::InferenceError::Worker)?,
            )
        });
        cx.spawn(async move |view, cx| {
            let result = worker.await;
            let _ = view.update(cx, |view, cx| {
                view.reminders.profile_busy = false;
                match result {
                    Ok(rows) => view.reminders.model_candidates = Some(rows),
                    Err(error) => view.status = error.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(windows)]
    fn apply_model_selection(&mut self, cx: &mut Context<Self>) {
        if self.reminders.working() || self.pending.is_some() || self.voice.active() {
            return;
        }
        let Some(model) = self.reminders.model_preview.take() else {
            return;
        };
        let profile = self.context_profile;
        let session = if model == self.model_selection {
            None
        } else {
            self.warm_session.take()
        };
        self.reminders.profile_busy = true;
        self.status = "Memeriksa SHA-256 GGUF…".into();
        let worker = cx.background_executor().spawn(async move {
            fairy_inference::verify_model_selection(model)?;
            if let Some(session) = session {
                session.finish().await?;
            }
            fairy_inference::save_engine_preferences(profile, model)
        });
        cx.spawn(async move |view, cx| {
            let result = worker.await;
            let _ = view.update(cx, |view, cx| {
                view.reminders.profile_busy = false;
                view.status = match result {
                    Ok(()) => {
                        view.model_selection = model;
                        "GGUF terverifikasi dan disimpan untuk sesi berikutnya.".into()
                    }
                    Err(error) => error.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(windows)]
    fn apply_context_profile(&mut self, cx: &mut Context<Self>) {
        if self.reminders.working() || self.pending.is_some() || self.voice.active() {
            return;
        }
        let Some(profile) = self.reminders.profile_preview.take() else {
            return;
        };
        let model = self.model_selection;
        let session = if self.context_profile == profile {
            None
        } else {
            self.warm_session.take()
        };
        self.reminders.profile_busy = true;
        if session.is_some() {
            self.status = "Melepas model sebelum mengganti profil…".into();
        } else {
            self.status = "Menyimpan profil engine…".into();
        }
        let worker = cx.background_executor().spawn(async move {
            if let Some(session) = session {
                session.finish().await?;
            }
            fairy_inference::save_engine_preferences(profile, model)
        });
        cx.spawn(async move |view, cx| {
            let result = worker.await;
            let _ = view.update(cx, |view, cx| {
                view.reminders.profile_busy = false;
                view.status = match result {
                    Ok(()) => {
                        view.context_profile = profile;
                        format!("Profil {} disimpan untuk sesi berikutnya.", profile.label())
                    }
                    Err(error) => error.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    #[cfg(windows)]
    fn confirm_staged_install(&mut self, cx: &mut Context<Self>) {
        if !self.reminders.install_action_available()
            || self.pending.is_some()
            || self.voice.active()
        {
            return;
        }
        if let Some(deadline) = self.reminders.install_approval.take() {
            if Instant::now() >= deadline {
                self.status = "Konfirmasi instalasi kedaluwarsa.".into();
                cx.notify();
                return;
            }
            self.reminders.install_busy = true;
            self.status = "Memverifikasi 56 file paket b13335…".into();
            let worker = cx.background_executor().spawn(async move {
                fairy_inference::install_staged_pinned_package()?;
                let workspace = fairy_platform::workspace_root()
                    .map_err(|_| fairy_inference::InferenceError::Worker)?;
                let root = workspace
                    .parent()
                    .ok_or(fairy_inference::InferenceError::Worker)?;
                Ok::<_, fairy_inference::InferenceError>(fairy_inference::engine_inventory(root))
            });
            cx.spawn(async move |view, cx| {
                let result = worker.await;
                let _ = view.update(cx, |view, cx| {
                    view.reminders.install_busy = false;
                    view.status = match result {
                        Ok(inventory) => {
                            view.reminders.engine_inventory = Some(inventory);
                            "Paket b13335 terpasang. Aktivasi tersedia sebagai langkah terpisah."
                                .into()
                        }
                        Err(error) => error.to_string(),
                    };
                    cx.notify();
                });
            })
            .detach();
        } else {
            let ttl = Duration::from_secs(120);
            let deadline = Instant::now() + ttl;
            self.reminders.install_approval = Some(deadline);
            let timer = cx.background_executor().timer(ttl);
            cx.spawn(async move |view, cx| {
                timer.await;
                let _ = view.update(cx, |view, cx| {
                    if view.reminders.install_approval == Some(deadline) {
                        view.reminders.install_approval = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }
    pub(super) fn start_reminder_scheduler(cx: &mut Context<Self>) {
        let worker = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                let reminders = worker.spawn(async { reminder_tick() }).await;
                if view
                    .update(cx, |view, cx| {
                        let old_count = view.reminders.due_count;
                        match reminders {
                            Ok((rows, count)) => {
                                view.reminders.rows = rows;
                                if !view.reminders.open {
                                    view.reminders.due_count =
                                        view.reminders.due_count.saturating_add(count);
                                }
                                view.reminders.scheduler_error = None;
                            }
                            Err(error) => view.reminders.scheduler_error = Some(error.to_string()),
                        }
                        if view.reminders.open || view.reminders.due_count != old_count {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
                worker.timer(POLL).await;
                if view.update(cx, |_, _| {}).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn start_resource_sampling(cx: &mut Context<Self>) {
        let Ok(workspace) = fairy_platform::workspace_root() else {
            return;
        };
        let root = workspace.parent().unwrap_or(&workspace).to_owned();
        let worker = cx.background_executor().clone();
        let sampling_epoch = Instant::now();
        cx.spawn(async move |view, cx| {
            loop {
                let started = Instant::now();
                let root = root.clone();
                let (metrics, inventory) = worker
                    .spawn(async move {
                        #[cfg(windows)]
                        let inventory = fairy_inference::engine_inventory(&root);
                        #[cfg(not(windows))]
                        let inventory = ();
                        (fairy_platform::system_status(&root), inventory)
                    })
                    .await;
                let Ok(active) = view.update(cx, |view, cx| {
                    #[cfg(windows)]
                    {
                        view.reminders.engine_inventory = Some(inventory);
                    }
                    #[cfg(not(windows))]
                    let () = inventory;
                    let dedicated_vram_free_bytes = metrics
                        .gpu_memory_total_bytes
                        .zip(metrics.gpu_memory_used_bytes)
                        .and_then(|(total, used)| total.checked_sub(used));
                    view.governor.sample(
                        sampling_epoch.elapsed(),
                        fairy_core::ResourceSample {
                            ram_available_bytes: metrics.memory_available_bytes,
                            dedicated_vram_free_bytes,
                            disk_available_bytes: metrics.disk_available_bytes,
                            oom: false,
                        },
                    );
                    view.reminders.update_telemetry(metrics);
                    #[cfg(windows)]
                    view.recover_failed_candidate(cx);
                    if view.reminders.open
                        || view.inspector_visible()
                        || view.shell.page().is_some()
                    {
                        cx.notify();
                    }
                    view.pending.is_some() || view.voice.active() || view.reminders.working()
                }) else {
                    return;
                };
                let interval = Duration::from_secs(if active { 2 } else { 10 });
                worker
                    .timer(interval.saturating_sub(started.elapsed()))
                    .await;
                if view.update(cx, |_, _| {}).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn toggle_reminders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some()
            || self.voice.active()
            || self.local.blocks_navigation()
            || self.memory_open()
            || self.reminders.working()
        {
            return;
        }
        self.reminders.open = !self.reminders.open;
        #[cfg(windows)]
        {
            self.reminders.install_approval = None;
            self.reminders.profile_preview = None;
            self.reminders.model_preview = None;
        }
        self.reminders.due_count = 0;
        self.reminders.ocr_text = None;
        self.status = if self.reminders.open {
            "Siap."
        } else {
            self.backend.ready()
        }
        .into();
        self.reminders.nav.focus(window, cx);
        cx.notify();
    }

    pub(super) fn add_reminder(&mut self, cx: &mut Context<Self>) {
        if self.reminders.busy || self.reminders.ocr_busy {
            return;
        }
        let draft = self.prompt(cx);
        let Some((when, title)) = draft.split_once('|') else {
            self.status = "Gunakan format YYYY-MM-DD HH:MM | Judul.".into();
            cx.notify();
            return;
        };
        let title = title.trim().to_owned();
        let when = when.trim().to_owned();
        self.reminders.busy = true;
        self.status = "Menyimpan pengingat…".into();
        let work = cx.background_executor().spawn(async move {
            let due = parse_wib_datetime(&when)?;
            if due <= now_utc()? {
                return Err(fairy_memory::Error::Invalid(
                    "Pilih waktu WIB yang akan datang.",
                ));
            }
            let db = MemoryStore::open(&project_database()?)?;
            db.add_reminder(&title, due)
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.reminders.busy = false;
                view.status = match result {
                    Ok(id) => {
                        if view.prompt(cx) == draft {
                            view.set_line_input(view.reminder_input.clone(), String::new(), cx);
                        }
                        format!("Pengingat #{id} tersimpan.")
                    }
                    Err(error) => error.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_screenshot(&mut self, cx: &mut Context<Self>) {
        if self.reminders.ocr_busy || self.reminders.busy {
            return;
        }
        if !self.admit(fairy_core::WorkClass::Optional, cx) {
            return;
        }
        let draft = self.prompt(cx);
        let crop = if let Some(rect) = draft.strip_prefix("crop ") {
            let coordinates: Result<Vec<u32>, _> =
                rect.split(',').map(|part| part.trim().parse()).collect();
            match coordinates.as_deref() {
                Ok([x, y, width, height]) if *width > 0 && *height > 0 => {
                    Some(fairy_platform::Crop {
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                    })
                }
                _ => {
                    self.status = "Gunakan format crop x,y,lebar,tinggi dalam piksel.".into();
                    cx.notify();
                    return;
                }
            }
        } else {
            None
        };
        self.reminders.ocr_busy = true;
        self.reminders.ocr_text = None;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Pilih satu tangkapan layar lokal".into()),
        });
        let worker = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let result = match picker.await {
                Ok(Ok(Some(mut paths))) if paths.len() == 1 => {
                    let path = paths.remove(0);
                    #[cfg(windows)]
                    let warm_session = view
                        .update(cx, |view, _| view.warm_session.take())
                        .ok()
                        .flatten();
                    let ocr =
                        std::thread::Builder::new()
                            .name("fairy-ocr".into())
                            .spawn(move || {
                                #[cfg(windows)]
                                if let Some(session) = warm_session {
                                    session
                                        .finish_blocking()
                                        .map_err(|error| error.to_string())?;
                                }
                                let _slot = fairy_inference::claim_local_work()
                                    .map_err(|error| error.to_string())?;
                                fairy_platform::recognize_screenshot(&path, crop)
                                    .map_err(|error| error.to_string())
                            });
                    worker
                        .spawn(async move {
                            ocr.map_err(|_| "Worker OCR tidak tersedia.".to_owned())?
                                .join()
                                .map_err(|_| "Worker OCR berhenti mendadak.".to_owned())?
                                .map(Some)
                        })
                        .await
                }
                Ok(Ok(_)) => Ok(None),
                _ => Err("Pemilih tangkapan layar tidak tersedia.".into()),
            };
            let _ = view.update(cx, |view, cx| {
                view.reminders.ocr_busy = false;
                view.status = match result {
                    Ok(Some(text)) => {
                        view.reminders.ocr_text = Some(text);
                        "OCR lokal selesai.".into()
                    }
                    Ok(None) => "Pemilihan gambar dibatalkan.".into(),
                    Err(error) => error,
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn reminder_navigation(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = if self.reminders.open {
            "Kembali ke chat".into()
        } else if self.reminders.due_count > 0 {
            format!("Pengingat & status ({})", self.reminders.due_count)
        } else {
            "Pengingat & status".into()
        };
        control("reminders-nav", label, &self.reminders.nav, window)
            .on_click(cx.listener(|view, _, window, cx| view.toggle_reminders(window, cx)))
            .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") && !event.is_held {
                    view.toggle_reminders(window, cx);
                    cx.stop_propagation();
                }
            }))
    }

    pub(super) fn reminder_body(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let panel = &self.reminders;
        let resource_state = match self
            .governor
            .decision(fairy_core::WorkClass::Essential)
            .state
        {
            fairy_core::ResourceState::Normal => "Normal",
            fairy_core::ResourceState::Pressure => "Tekanan resource",
            fairy_core::ResourceState::Critical => "Kritis",
            fairy_core::ResourceState::Recovery => "Pemulihan",
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .flex_1()
            .min_h_0()
            .child(
                control(
                    "ocr-select",
                    if panel.ocr_busy {
                        "Memproses gambar…"
                    } else {
                        "OCR tangkapan layar"
                    }
                    .into(),
                    &panel.ocr_focus,
                    window,
                )
                .on_click(cx.listener(|view, _, _, cx| view.choose_screenshot(cx)))
                .on_key_down(cx.listener(
                    |view, event: &gpui::KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space")
                            && !event.is_held
                        {
                            view.choose_screenshot(cx);
                            cx.stop_propagation();
                        }
                    },
                )),
            )
            .child(
                div()
                    .id("reminder-results")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.engine_inventory_view(cx))
                    .child("Izin: lokal · OCR hanya saat memilih gambar")
                    .child(format!("Resource · {resource_state}"))
                    .child("Area OCR maksimal 1280 px per sisi. Ketik crop x,y,lebar,tinggi untuk memotong gambar.")
                    .children(panel.pressure.iter().map(|warning| {
                        div()
                            .id("pressure-status")
                            .role(Role::Status)
                            .aria_label(warning.clone())
                            .child(warning.clone())
                    }))
                    .children(
                        panel
                            .telemetry
                            .iter()
                            .map(|metrics| div().child(metrics.to_string())),
                    )
                    .children(panel.scheduler_error.iter().map(|error| {
                        div()
                            .id("scheduler-status")
                            .role(Role::Status)
                            .aria_label(error.clone())
                            .child(error.clone())
                    }))
                    .children(panel.ocr_text.iter().map(|text| {
                        div()
                            .id("recognized-image-text")
                            .role(Role::Group)
                            .aria_label(text.clone())
                            .child(text.clone())
                    }))
                    .child(div().mt_2().child("Pengingat WIB"))
                    .when(
                        panel.rows.is_empty() && panel.scheduler_error.is_none(),
                        |list| list.child("Belum ada pengingat."),
                    )
                    .children(panel.rows.iter().map(|item| {
                        let when = format_wib_datetime(item.due_utc)
                            .unwrap_or_else(|_| "Waktu tidak valid".into());
                        let state = if item.delivered {
                            "Jatuh tempo"
                        } else {
                            "Terjadwal"
                        };
                        let label = format!("{state} · {when} · {}", item.title);
                        div()
                            .id(("reminder-row", item.id as usize))
                            .role(Role::Group)
                            .aria_label(label.clone())
                            .child(label)
                    })),
            )
            .child("Format: YYYY-MM-DD HH:MM | Judul")
    }

    pub(super) fn engine_inventory_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = &self.reminders;
        let mut rows = vec![self.backend.heading().to_owned()];
        #[cfg(windows)]
        {
            if let Some(inventory) = &panel.engine_inventory {
                let package = if inventory.engine_present {
                    "Ditemukan"
                } else {
                    "Tidak tersedia"
                };
                rows.push(format!(
                    "Paket llama.cpp {} · {package}",
                    inventory.pinned_version
                ));
                let registration = match inventory.registration {
                    fairy_inference::RegistrationStatus::Registered => {
                        "Tercatat dan diverifikasi saat registrasi"
                    }
                    fairy_inference::RegistrationStatus::Unregistered => "Belum terdaftar",
                    fairy_inference::RegistrationStatus::Invalid => "Metadata registry tidak valid",
                };
                rows.push(format!("Registry · {registration}"));
                let model = inventory
                    .model_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(inventory.model_path);
                let size = inventory.model_bytes.map_or_else(
                    || "Tidak tersedia".to_owned(),
                    |bytes| format!("{:.2} GiB", bytes as f64 / GIB as f64),
                );
                rows.push(format!("GGUF terkonfigurasi · {model} · {size}"));
            } else {
                rows.push("Memeriksa paket lokal…".into());
            }
            let session = if self
                .warm_session
                .as_ref()
                .is_some_and(|session| !session.is_closed())
            {
                "Sesi dikelola jendela ini"
            } else {
                "Tidak ada sesi yang dikelola jendela ini"
            };
            rows.push(session.into());
        }
        let free_vram = panel.telemetry.as_ref().and_then(|metrics| {
            metrics
                .gpu_memory_total_bytes?
                .checked_sub(metrics.gpu_memory_used_bytes?)
                .map(|bytes| bytes / MIB)
        });
        rows.push(free_vram.map_or_else(
            || "VRAM bebas · Tidak tersedia".into(),
            |mib| format!("VRAM bebas · {mib} MiB"),
        ));
        let card = div()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(gpui::rgb(0x414653))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Engine lokal"),
            )
            .children(rows.into_iter().enumerate().map(|(index, text)| {
                div()
                    .id(("engine-inventory-row", index))
                    .role(Role::Group)
                    .aria_label(text.clone())
                    .text_sm()
                    .whitespace_normal()
                    .child(text)
            }));
        #[cfg(windows)]
        let card = card
            .when(self.backend == crate::DesktopBackend::LlamaCpp && !self.gaming, |card| {
                let owned = self.warm_session.as_ref().is_some_and(|session| !session.is_closed());
                let label = if self.reminders.engine_stopping {
                    "Melepas engine…"
                } else if owned {
                    "Lepas model lokal"
                } else {
                    "Muat model lokal"
                };
                card.child(crate::kit_button("engine-load-control", label, &panel.engine_control_focus)
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_owned_engine(cx))))
            })
            .child(
                crate::kit_button(
                    "engine-install-preview",
                    if panel.install_preview { "Tutup preview instalasi" } else { "Preview instalasi" },
                    &panel.install_preview_focus,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.reminders.install_preview = !view.reminders.install_preview;
                    view.reminders.install_approval = None;
                    cx.notify();
                })),
            )
            .when(panel.install_preview, |card| {
                let preview = fairy_inference::pinned_install_preview();
                let lines = match preview {
                    Ok(plan) => {
                        let free = panel.telemetry.as_ref().and_then(|metrics| metrics.disk_available_bytes);
                        let min = plan.extracted_bytes + 15 * GIB;
                        let disk = free.map_or_else(|| "Disk bebas belum terukur.".into(), |available| {
                            format!("Disk bebas {:.2} GiB. Batas bawah {:.2} GiB termasuk cadangan 15 GiB.", available as f64 / GIB as f64, min as f64 / GIB as f64)
                        });
                        vec![
                            format!("llama.cpp {} · Windows x64 CUDA · {} file", plan.version, plan.file_count),
                            format!("Tujuan · {}", plan.target),
                            format!("Ukuran ekstraksi · {} byte", plan.extracted_bytes),
                            format!("Sumber offline · {}", plan.offline_source),
                            format!("Staging · {}", plan.staging_target),
                            disk,
                            "Staging memerlukan paket ekstraksi yang cocok dengan manifest lokal.".into(),
                        ]
                    }
                    Err(error) => vec![error.to_string()],
                };
                card.child(div().mt_2().children(lines.into_iter().enumerate().map(|(index, line)| {
                    div().id(("install-preview-row", index)).role(Role::Group)
                        .aria_label(line.clone()).text_sm().whitespace_normal().child(line)
                })))
                .when(panel.install_action_available(), |card| {
                    let label = if panel.install_approval.is_some() {
                        "Konfirmasi pasang b13335"
                    } else {
                        "Siapkan pemasangan b13335"
                    };
                    card.child(crate::kit_button("engine-install-confirm", label, &panel.install_action_focus)
                        .on_click(cx.listener(|view, _, _, cx| view.confirm_staged_install(cx))))
                })
            })
            .child(self.engine_version_controls(cx))
            .child(self.engine_profile_controls(cx))
            .child(self.known_good_controls(cx))
            .child(self.model_selection_controls(cx));
        #[cfg(not(windows))]
        let _ = cx;
        card
    }

    #[cfg(windows)]
    fn known_good_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let status = match self
            .reminders
            .engine_inventory
            .as_ref()
            .map(|entry| &entry.known_good)
        {
            Some(Ok(Some(record))) => format!(
                "Sesi chat terakhir terverifikasi · {} · {} · {} token",
                record.version,
                record.context.label(),
                record.effective_context,
            ),
            Some(Err(_)) => "Catatan sesi terverifikasi tidak dapat dibaca.".into(),
            _ => "Belum ada catatan sesi chat terverifikasi.".into(),
        };
        let restore = self
            .reminders
            .rollback_profile()
            .filter(|record| record.model == self.model_selection);
        div()
            .my_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id("known-good-profile")
                    .role(Role::Group)
                    .aria_label(status.clone())
                    .text_sm()
                    .child(status),
            )
            .children(restore.map(|record| {
                let context = record.context;
                crate::kit_button(
                    "preview-known-good",
                    "Tinjau pemulihan profil",
                    &self.reminders.restore_profile_focus,
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.reminders.profile_preview = Some(context);
                    view.reminders.profile_foci[2].focus(window, cx);
                    cx.notify();
                }))
            }))
    }

    #[cfg(windows)]
    fn engine_version_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use fairy_inference::{EngineVersion, VersionState};
        let panel = &self.reminders;
        div()
            .my_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                crate::kit_button(
                    "engine-version-inventory",
                    if panel.version_list_open {
                        "Tutup daftar versi"
                    } else {
                        "Lihat versi engine"
                    },
                    &panel.version_list_focus,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.reminders.version_list_open = !view.reminders.version_list_open;
                    cx.notify();
                })),
            )
            .when(panel.version_list_open, |group| {
                let rows: Vec<String> = match panel
                    .engine_inventory
                    .as_ref()
                    .map(|inventory| &inventory.versions)
                {
                    Some(Ok(versions)) if versions.is_empty() => {
                        vec!["Belum ada paket llama.cpp.".into()]
                    }
                    Some(Ok(versions)) => versions
                        .iter()
                        .map(|version| {
                            let state = match version.state {
                                VersionState::Pinned => "Paket dipin untuk llama.cpp",
                                VersionState::Unverified => "Paket ditemukan, perlu verifikasi",
                                VersionState::Incomplete => {
                                    "Paket tidak lengkap atau folder tidak valid"
                                }
                            };
                            format!("{} · {state}", version.tag)
                        })
                        .collect(),
                    Some(Err(_)) => vec!["Daftar versi tidak dapat dibaca dengan aman.".into()],
                    None => vec!["Membaca daftar versi…".into()],
                };
                group
                    .child(
                        div()
                            .id("installed-engine-versions")
                            .max_h(gpui::px(176.))
                            .overflow_y_scroll()
                            .children(rows.into_iter().enumerate().map(|(index, text)| {
                                div()
                                    .id(("installed-engine-version", index))
                                    .role(Role::Group)
                                    .aria_label(text.clone())
                                    .text_sm()
                                    .whitespace_normal()
                                    .child(text)
                            })),
                    )
                    .when(self.backend == crate::DesktopBackend::LlamaCpp && !self.gaming, |group| {
                        let target = match self.engine_version {
                            EngineVersion::Baseline => EngineVersion::Candidate,
                            EngineVersion::Candidate => EngineVersion::Baseline,
                        };
                        group
                            .child(format!("Versi sesi ini · {}", self.engine_version.label()))
                            .child(crate::kit_button(
                                "preview-engine-version",
                                format!("Tinjau {}", target.label()),
                                &panel.version_foci[0],
                            ).on_click(cx.listener(move |view, _, _, cx| {
                                view.reminders.version_preview = Some(target);
                                cx.notify();
                            })))
                            .when(panel.version_preview == Some(target), |group| {
                                let owned = self.warm_session.as_ref().is_some_and(|session| !session.is_closed());
                                group
                                    .child(if owned {
                                        "Lepas model aktif sebelum mengganti versi."
                                    } else {
                                        "FAIRY akan memverifikasi paket dan memuat model untuk sesi ini."
                                    })
                                    .when(!owned && !panel.working(), |group| {
                                        group.child(crate::kit_button(
                                            "confirm-engine-version",
                                            format!("Aktifkan {}", target.label()),
                                            &panel.version_foci[1],
                                        ).on_click(cx.listener(move |view, _, _, cx| {
                                            if view.reminders.working() || view.pending.is_some() || view.voice.active()
                                                || view.warm_session.as_ref().is_some_and(|session| !session.is_closed())
                                                || !view.admit(fairy_core::WorkClass::Heavy, cx)
                                            {
                                                return;
                                            }
                                            view.reminders.version_preview = None;
                                            view.preload_engine_version(target, cx);
                                        })))
                                    })
                            })
                    })
            })
    }

    #[cfg(windows)]
    fn engine_profile_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use fairy_inference::ContextProfile;
        let panel = &self.reminders;
        let selected = format!("Profil sesi berikutnya · {}", self.context_profile.label());
        div()
            .my_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id("next-context-profile")
                    .role(Role::Group)
                    .aria_label(selected.clone())
                    .text_sm()
                    .child(selected),
            )
            .when(!panel.profile_busy, |group| {
                group.child(
                    div().flex().flex_wrap().gap_2().children(
                        [ContextProfile::Balanced, ContextProfile::Pressure]
                            .into_iter()
                            .enumerate()
                            .map(|(index, profile)| {
                                crate::kit_button(
                                    ("preview-context-profile", index),
                                    format!("Tinjau {}", profile.label()),
                                    &panel.profile_foci[index],
                                )
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.reminders.profile_preview = Some(profile);
                                        cx.notify();
                                    },
                                ))
                            }),
                    ),
                )
            })
            .children(panel.profile_preview.map(|profile| {
                let detail = match profile {
                    ContextProfile::Balanced => {
                        "Balanced · 4096 token, turun ke 2048 saat VRAM terbatas."
                    }
                    ContextProfile::Pressure => {
                        "Pressure · Batas konteks 2048 token untuk menghemat VRAM."
                    }
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .id("context-profile-detail")
                            .role(Role::Group)
                            .aria_label(detail)
                            .text_sm()
                            .child(detail),
                    )
                    .child(
                        crate::kit_button(
                            "apply-context-profile",
                            format!("Terapkan {}", profile.label()),
                            &panel.profile_foci[2],
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.apply_context_profile(cx))),
                    )
            }))
    }

    #[cfg(windows)]
    fn model_selection_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use fairy_inference::ModelCompatibility;
        let panel = &self.reminders;
        let label = if panel.model_candidates.is_some() {
            "Tutup daftar GGUF"
        } else {
            "Pilih GGUF"
        };
        div().flex().flex_col().gap_2()
            .when(!panel.profile_busy, |group| group.child(
                crate::kit_button("model-catalog", label, &panel.model_foci[0])
                    .on_click(cx.listener(|view, _, _, cx| view.list_models(cx))),
            ))
            .children(panel.model_candidates.as_ref().map(|rows| {
                div().max_h(gpui::px(180.)).id("model-catalog-rows").overflow_y_scroll()
                    .children(rows.iter().enumerate().map(|(index, candidate)| {
                        let status = match candidate.compatibility {
                            ModelCompatibility::Pinned(_) => "Kandidat paket terverifikasi",
                            ModelCompatibility::Projector => "Proyektor visual",
                            ModelCompatibility::InvalidGguf => "Header GGUF tidak valid",
                            ModelCompatibility::Unverified => "Kompatibilitas belum terverifikasi",
                        };
                        let label = format!("{} · {:.2} GiB · {status}", candidate.name, candidate.bytes as f64 / GIB as f64);
                        div().mb_2().child(
                            div().id(("model-candidate", index)).role(Role::Group)
                                .aria_label(label.clone()).text_sm().whitespace_normal().child(label),
                        ).when(!panel.profile_busy, |row| {
                            if let ModelCompatibility::Pinned(model) = candidate.compatibility {
                                row.child(crate::kit_button(("model-preview", index), "Tinjau model Qwen", &panel.model_foci[1])
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.reminders.model_preview = Some(model);
                                        cx.notify();
                                    })))
                            } else { row }
                        })
                    }))
            }))
            .when(panel.model_preview.is_some() && !panel.profile_busy, |group| {
                group.child("Qwen 3.5 4B Q5_K_M · Model chat lokal. SHA-256 diperiksa sebelum diterapkan.")
                    .child(crate::kit_button("apply-model-selection", "Terapkan model Qwen", &panel.model_foci[2])
                        .on_click(cx.listener(|view, _, _, cx| view.apply_model_selection(cx))))
            })
    }
}
