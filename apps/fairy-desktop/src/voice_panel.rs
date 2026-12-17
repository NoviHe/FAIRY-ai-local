use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use fairy_voice::{
    CAPTURE_LIMIT, Capture, MicrophoneChoice, PREFERRED_INPUT, Transcriber, has_speech_energy,
    microphones,
};
use gpui::{
    Anchor, Context, FocusHandle, ScrollHandle, Window, anchored, deferred, div, prelude::*, px,
    rgb,
};

use crate::Desktop;

const RUN: u8 = 0;
const FINISH: u8 = 1;
const CANCEL: u8 = 2;
const TRANSCRIBING: u8 = 3;
const PLAYING: u8 = 4;

pub(super) struct VoicePanel {
    operation: Option<Arc<AtomicU8>>,
    muted: bool,
    holding: bool,
    focus: FocusHandle,
    mute_focus: FocusHandle,
    speak_focus: FocusHandle,
    input_focus: FocusHandle,
    input: MicrophoneChoice,
    input_options: Vec<(MicrophoneChoice, FocusHandle)>,
    loading_inputs: bool,
    input_scroll: ScrollHandle,
}

impl VoicePanel {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let focus = cx.focus_handle();
        cx.on_blur(&focus, window, |view, _, cx| view.cancel_hold(cx))
            .detach();
        cx.observe_window_activation(window, |view, window, cx| {
            if !window.is_window_active() {
                view.cancel_hold(cx);
            }
            cx.notify();
        })
        .detach();
        Self {
            operation: None,
            muted: false,
            holding: false,
            focus,
            mute_focus: cx.focus_handle(),
            speak_focus: cx.focus_handle(),
            input_focus: cx.focus_handle(),
            input: MicrophoneChoice::default(),
            input_options: Vec::new(),
            loading_inputs: false,
            input_scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn active(&self) -> bool {
        self.operation.is_some()
    }

    pub(super) fn core_state(&self) -> Option<crate::core_avatar::CoreState> {
        use crate::core_avatar::CoreState::{Listening, Speaking, Thinking};
        match self.operation.as_ref()?.load(Ordering::Acquire) {
            RUN => Some(Listening),
            FINISH | TRANSCRIBING => Some(Thinking),
            PLAYING => Some(Speaking),
            _ => None,
        }
    }

    pub(super) fn focus_order(&self) -> impl Iterator<Item = &FocusHandle> {
        [&self.input_focus]
            .into_iter()
            .chain(self.input_options.iter().map(|(_, focus)| focus))
            .chain([&self.focus, &self.speak_focus, &self.mute_focus])
    }

    pub(super) fn reveal_input_option(&self, focus: &FocusHandle) {
        if let Some(index) = self
            .input_options
            .iter()
            .position(|(_, option)| option == focus)
        {
            self.input_scroll.scroll_to_item(index);
        }
    }
}

impl Drop for VoicePanel {
    fn drop(&mut self) {
        if let Some(operation) = &self.operation {
            operation.store(CANCEL, Ordering::Release);
        }
    }
}

impl Desktop {
    fn toggle_input_options(&mut self, cx: &mut Context<Self>) {
        if self.voice.active() || self.voice.loading_inputs {
            return;
        }
        if !self.voice.input_options.is_empty() {
            self.voice.input_options.clear();
            cx.notify();
            return;
        }
        self.voice.loading_inputs = true;
        let worker = std::thread::Builder::new()
            .name("fairy-microphones".into())
            .spawn(microphones);
        let task = cx
            .background_executor()
            .spawn(async move { worker.ok()?.join().ok()?.ok() });
        cx.spawn(async move |view, cx| {
            let inputs = task.await;
            let _ = view.update(cx, |view, cx| {
                view.voice.loading_inputs = false;
                if let Some(mut inputs) = inputs {
                    inputs.sort_by_key(|device| {
                        (device.name != PREFERRED_INPUT, device.name.clone())
                    });
                    view.voice.input_scroll = ScrollHandle::new();
                    view.voice.input_options = [
                        MicrophoneChoice::Preferred,
                        MicrophoneChoice::WindowsDefault,
                    ]
                    .into_iter()
                    .chain(inputs.into_iter().map(MicrophoneChoice::Device))
                    .map(|choice| (choice, cx.focus_handle()))
                    .collect();
                } else {
                    view.status = "Gagal membaca daftar mikrofon.".into();
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select_input(
        &mut self,
        choice: MicrophoneChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.voice.active() {
            return;
        }
        self.voice.input = choice;
        self.voice.input_options.clear();
        self.voice.input_focus.focus(window, cx);
        cx.notify();
    }

    fn read_answer(&mut self, cx: &mut Context<Self>) {
        if self.hybrid_live_in_flight() {
            return;
        }
        #[cfg(windows)]
        if self.reminders.engine_transitioning() {
            return;
        }
        if let Some(operation) = &self.voice.operation {
            if operation.load(Ordering::Acquire) == PLAYING {
                operation.store(CANCEL, Ordering::Release);
                cx.notify();
            }
            return;
        }
        if self.pending.is_some() || self.local.blocks_navigation() {
            return;
        }
        let Some(answer) = self.chat.as_ref().and_then(|chat| chat.history.last()) else {
            self.status = "Belum ada jawaban untuk dibacakan.".into();
            cx.notify();
            return;
        };
        let text = &answer.turn.assistant;
        let text = text[..text.floor_char_boundary(text.len().min(500))].to_owned();
        if !self.admit(fairy_core::WorkClass::Interactive, cx) {
            return;
        }
        let operation = Arc::new(AtomicU8::new(PLAYING));
        self.voice.operation = Some(Arc::clone(&operation));
        self.status = "Menyiapkan bacaan Piper lokal…".into();
        #[cfg(windows)]
        let warm_session = self.warm_session.take();
        let work = cx.background_executor().spawn(async move {
            #[cfg(windows)]
            if let Some(session) = warm_session {
                session.finish().await.map_err(|error| error.to_string())?;
            }
            let _slot = fairy_inference::claim_local_work().map_err(|error| error.to_string())?;
            let workspace =
                fairy_platform::workspace_root().map_err(|_| "Lokasi Piper tidak tersedia.")?;
            let root = workspace.parent().ok_or("Lokasi Piper tidak tersedia.")?;
            fairy_voice::speak(root, &text, || operation.load(Ordering::Acquire) == CANCEL)
                .map_err(str::to_owned)
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                let cancelled = view
                    .voice
                    .operation
                    .take()
                    .is_some_and(|op| op.load(Ordering::Acquire) == CANCEL);
                view.status = if cancelled {
                    "Bacaan dihentikan.".into()
                } else {
                    result.map_or_else(|error| error, |_| "Bacaan selesai.".into())
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn cancel_hold(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.voice.holding)
            && let Some(operation) = &self.voice.operation
        {
            operation.store(CANCEL, Ordering::Release);
            cx.notify();
        }
    }

    fn toggle_microphone(&mut self, cx: &mut Context<Self>) {
        if self.voice.muted {
            return;
        }
        if let Some(operation) = &self.voice.operation {
            let _ = operation.compare_exchange(RUN, FINISH, Ordering::AcqRel, Ordering::Acquire);
            cx.notify();
            return;
        }
        self.start_microphone(false, cx);
    }

    fn start_microphone(&mut self, hold: bool, cx: &mut Context<Self>) {
        if self.hybrid_live_in_flight() {
            return;
        }
        #[cfg(windows)]
        if self.reminders.engine_transitioning() {
            return;
        }
        if self.voice.muted
            || self.voice.active()
            || self.pending.is_some()
            || self.local.blocks_navigation()
            || self.memory_open()
            || self.voice.loading_inputs
        {
            return;
        }
        if !self.admit(fairy_core::WorkClass::Interactive, cx) {
            return;
        }
        self.voice.input_options.clear();
        let input = self.voice.input.clone();
        let threads = if self.gaming { 2 } else { 4 };
        let operation = Arc::new(AtomicU8::new(RUN));
        self.voice.operation = Some(Arc::clone(&operation));
        self.voice.holding = hold;
        #[cfg(windows)]
        let warm_session = self.warm_session.take();
        self.status = if hold {
            "Merekam. Lepas Spasi untuk selesai (maksimal 15 detik)."
        } else {
            "Rekam hingga 15 detik. Pilih Selesai merekam untuk berhenti lebih awal."
        }
        .into();
        // CPAL's WASAPI backend initializes COM as STA, which can conflict
        // with COM already initialized on a shared GPUI worker.
        let worker = std::thread::Builder::new()
            .name("fairy-microphone".into())
            .spawn(move || -> Result<Option<String>, String> {
                #[cfg(windows)]
                if let Some(session) = warm_session {
                    session
                        .finish_blocking()
                        .map_err(|error| error.to_string())?;
                }
                let _slot =
                    fairy_inference::claim_local_work().map_err(|error| error.to_string())?;
                let root =
                    fairy_platform::workspace_root().map_err(|_| "Lokasi model tidak tersedia.")?;
                let model = root
                    .with_file_name("model")
                    .join("whispers")
                    .join("ggml-base-q5_1.bin");
                if !model.is_file() {
                    return Err("Model Whisper Base tidak ditemukan.".into());
                }
                if operation.load(Ordering::Acquire) != RUN {
                    return Ok(None);
                }
                let capture = Capture::start_with(&input)
                    .map_err(|error| format!("Gagal membuka mikrofon: {error}"))?;
                let start = Instant::now();
                while operation.load(Ordering::Acquire) == RUN
                    && start.elapsed() < CAPTURE_LIMIT
                    && (hold || !capture.trailing_silence())
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if operation.load(Ordering::Acquire) == CANCEL {
                    return Ok(None);
                }
                // A mute racing with stop must win before the worker starts transcription.
                if operation
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                        (state != CANCEL).then_some(TRANSCRIBING)
                    })
                    .is_err()
                {
                    return Ok(None);
                }
                let samples = capture.stop().map_err(|_| "Rekaman gagal.")?;
                if !has_speech_energy(&samples) {
                    return Err("Rekaman terlalu pelan atau terlalu pendek.".into());
                }
                let decoder =
                    Transcriber::open(&model).map_err(|_| "Gagal memuat Whisper Base.")?;
                decoder
                    .transcribe_with_threads(&samples, "id", threads)
                    .map(Some)
                    .map_err(|_| "Transkripsi gagal atau kosong.".into())
            });
        let task = cx.background_executor().spawn(async move {
            worker
                .map_err(|error| format!("Gagal memulai worker mikrofon: {error}"))?
                .join()
                .map_err(|_| "Worker mikrofon berhenti mendadak.".to_owned())?
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                view.voice.holding = false;
                let canceled = view
                    .voice
                    .operation
                    .take()
                    .is_some_and(|operation| operation.load(Ordering::Acquire) == CANCEL);
                view.status = match (canceled, result) {
                    (true, _) | (_, Ok(None)) => "Rekaman dibatalkan.".into(),
                    (_, Err(error)) => error,
                    (_, Ok(Some(text))) => {
                        let draft = view.prompt(cx);
                        let draft = if draft.is_empty() {
                            text
                        } else {
                            format!("{draft} {text}")
                        };
                        view.set_chat_draft(draft, cx);
                        view.clear_memory_preview();
                        "Transkrip siap ditinjau. Kirim jika sudah benar.".into()
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn voice_controls(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = self
            .voice
            .operation
            .as_ref()
            .map(|op| op.load(Ordering::Acquire));
        let microphone = match state {
            Some(RUN) => "Selesai merekam",
            Some(FINISH | TRANSCRIBING | CANCEL) => "Menunggu transkrip",
            _ => "Rekam suara",
        };
        let mute = if self.voice.muted {
            "Buka mute mikrofon"
        } else {
            "Mute mikrofon"
        };
        let playback = if self
            .voice
            .operation
            .as_ref()
            .is_some_and(|operation| operation.load(Ordering::Acquire) == PLAYING)
        {
            "Hentikan bacaan"
        } else {
            "Bacakan jawaban"
        };
        let button = |id: gpui::ElementId, text: gpui::SharedString, focus: &FocusHandle| {
            crate::kit_button(id, text, focus)
        };
        let input_label = |choice: &MicrophoneChoice| -> gpui::SharedString {
            match choice {
                MicrophoneChoice::Preferred => format!("Otomatis · {PREFERRED_INPUT}").into(),
                MicrophoneChoice::WindowsDefault => "Default Windows".into(),
                MicrophoneChoice::Device(device) => device.name.clone().into(),
            }
        };
        let selector = if self.voice.loading_inputs {
            "Membaca daftar mikrofon…".into()
        } else {
            format!("Pilih mikrofon · {}  ▾", input_label(&self.voice.input)).into()
        };
        let controls = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                button("voice-record".into(), microphone.into(), &self.voice.focus)
                    .tooltip("Tahan Spasi untuk merekam, lalu lepas untuk selesai.")
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_microphone(cx)))
                    .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "space" if window.is_window_active() && !event.is_held => {
                                view.start_microphone(true, cx);
                            }
                            "enter" if !event.is_held => view.toggle_microphone(cx),
                            "escape" if view.voice.holding => view.cancel_hold(cx),
                            "space" | "enter" => {}
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .on_key_up(cx.listener(|view, event: &gpui::KeyUpEvent, _, cx| {
                        if event.keystroke.key == "space" && std::mem::take(&mut view.voice.holding)
                        {
                            view.toggle_microphone(cx);
                            cx.stop_propagation();
                        }
                    })),
            )
            .child(
                button(
                    "voice-read".into(),
                    playback.into(),
                    &self.voice.speak_focus,
                )
                .on_click(cx.listener(|view, _, _, cx| view.read_answer(cx))),
            )
            .child(
                button("voice-mute".into(), mute.into(), &self.voice.mute_focus).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.voice.muted = !view.voice.muted;
                        if view.voice.muted
                            && let Some(operation) = &view.voice.operation
                        {
                            operation.store(CANCEL, Ordering::Release);
                        }
                        view.status = if view.voice.muted {
                            "Mikrofon dimute."
                        } else {
                            "Mikrofon siap."
                        }
                        .into();
                        cx.notify();
                    }),
                ),
            );
        div()
            .relative()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                button("voice-input".into(), selector, &self.voice.input_focus)
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_input_options(cx)))
                    .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, _, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" | "space" => view.toggle_input_options(cx),
                            "escape" if !view.voice.input_options.is_empty() => {
                                view.voice.input_options.clear();
                                cx.notify();
                            }
                            _ => return,
                        }
                        cx.stop_propagation();
                    })),
            )
            .when(!self.voice.input_options.is_empty(), |panel| {
                panel.child(
                    div().absolute().left_0().top_0().child(deferred(
                        anchored()
                            .anchor(Anchor::BottomLeft)
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                div()
                                    .id("voice-input-options")
                                    .w((window.viewport_size().width - px(32.)).min(px(480.)))
                                    .max_h(px(176.))
                                    .bg(rgb(0x202630))
                                    .border_1()
                                    .border_color(rgb(0x414653))
                                    .rounded_md()
                                    .p_1()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.voice.input_scroll)
                                    .children(self.voice.input_options.iter().enumerate().map(
                                        |(index, (choice, focus))| {
                                            let mouse_choice = choice.clone();
                                            let key_choice = choice.clone();
                                            button(
                                    ("voice-input-option", index).into(),
                                    input_label(choice),
                                    focus,
                                )
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.select_input(mouse_choice.clone(), window, cx);
                                }))
                                .on_key_down(cx.listener(
                                    move |view, event: &gpui::KeyDownEvent, window, cx| {
                                        match event.keystroke.key.as_str() {
                                            "enter" | "space" => {
                                                view.select_input(key_choice.clone(), window, cx)
                                            }
                                            "escape" => {
                                                view.voice.input_options.clear();
                                                view.voice.input_focus.focus(window, cx);
                                                cx.notify();
                                            }
                                            _ => return,
                                        }
                                        cx.stop_propagation();
                                    },
                                ))
                                        },
                                    )),
                            ),
                    )),
                )
            })
            .child(controls)
    }
}
