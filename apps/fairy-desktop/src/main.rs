use std::time::{Duration, Instant};

use fairy_core::{Admission, ResourceGovernor, SmokeRequest, WorkClass};
use fairy_inference::{ChatRequest, ChatTurn, InferenceError, MAX_PROMPT_BYTES, launch};
#[cfg(windows)]
use fairy_inference::{ContextProfile, EngineVersion, ModelSelection, WarmSession};
use gpui::Focusable;
use gpui::{
    Animation, AnimationExt, App, Bounds, ClipboardItem, Context, FocusHandle, KeyBinding, Role,
    ScrollHandle, Task, TitlebarOptions, Window, WindowBounds, WindowOptions, actions, div,
    prelude::*, px, rgb, size,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{
    Input as KitInput, InputEvent, InputState, Textarea, TextareaState,
};

actions!(fairy_desktop, [Tab, TabPrev]);

mod blue_shell;
mod core_avatar;
mod hybrid_preview;
mod local_tools;
mod memory_panel;
mod reminder_panel;
#[cfg(windows)]
mod tray;
mod voice_panel;
use local_tools::LocalTools;
use memory_panel::MemoryPanel;
use reminder_panel::ReminderPanel;
use voice_panel::VoicePanel;

struct Desktop {
    run_focus: FocusHandle,

    chat_input: gpui::Entity<InputState>,
    note_input: gpui::Entity<TextareaState>,
    reminder_input: gpui::Entity<InputState>,
    window_handle: gpui::AnyWindowHandle,
    status: String,
    pending: Option<Task<()>>,
    chat: Option<Chat>,
    memory: Option<MemoryPanel>,
    local: LocalTools,
    voice: VoicePanel,
    voice_open: bool,
    voice_toggle: FocusHandle,
    reminders: ReminderPanel,
    motion: bool,
    governor: ResourceGovernor,
    gaming: bool,
    backend: DesktopBackend,
    shell: blue_shell::Shell,
    hybrid_preview: Option<hybrid_preview::HybridPreview>,
    #[cfg(windows)]
    warm_session: Option<WarmSession>,
    #[cfg(windows)]
    context_profile: ContextProfile,
    #[cfg(windows)]
    model_selection: ModelSelection,
    #[cfg(windows)]
    engine_version: EngineVersion,
    #[cfg(windows)]
    closing: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DesktopBackend {
    #[cfg(windows)]
    LlamaCpp,
    Lu,
    Essential,
}

impl DesktopBackend {
    fn heading(self) -> &'static str {
        match self {
            #[cfg(windows)]
            Self::LlamaCpp => "FAIRY · llama.cpp CUDA",
            Self::Lu => "FAIRY · LU lokal",
            Self::Essential => "FAIRY · Essential",
        }
    }

    fn hero_caption(self) -> &'static str {
        match self {
            #[cfg(windows)]
            Self::LlamaCpp => "Qwen 3.5 4B · Q5_K_M · Local",
            Self::Lu => "LU · Local",
            Self::Essential => "Essential",
        }
    }

    fn ready(self) -> &'static str {
        match self {
            #[cfg(windows)]
            Self::LlamaCpp => "Siap • llama.cpp CUDA",
            Self::Lu => "Siap • LU lokal",
            Self::Essential => "Siap • Essential",
        }
    }
}

struct Chat {
    history: Vec<ChatEntry>,
    pending_prompt: Option<String>,
    cancelled: bool,
    copy_focus: FocusHandle,
    reset_focus: FocusHandle,
    scroll: ScrollHandle,
    reading: bool,
    reading_focus: FocusHandle,
}

struct ChatEntry {
    turn: ChatTurn,
    local_only: bool,
    elapsed: Option<Duration>,
}

fn kit_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    focus: &FocusHandle,
) -> Button {
    Button::new(id).outline().label(label).track_focus(focus)
}
fn prompt_bubble(prompt: String) -> impl IntoElement {
    div().flex().justify_end().pb_3().child(
        div()
            .max_w_full()
            .rounded_lg()
            .bg(rgb(0x223641))
            .px_4()
            .py_2()
            .whitespace_normal()
            .child(prompt),
    )
}

impl Desktop {
    fn toggle_reading(&mut self, cx: &mut Context<Self>) {
        if let Some(chat) = &mut self.chat {
            chat.reading = !chat.reading;
            cx.notify();
        }
    }

    fn admit(&mut self, work: WorkClass, cx: &mut Context<Self>) -> bool {
        if self.gaming && matches!(work, WorkClass::Heavy | WorkClass::Optional) {
            self.status = "Profil Gaming menunda chat lokal dan OCR.".into();
            cx.notify();
            return false;
        }
        let decision = self.governor.decision(work);
        if decision.admission == Admission::Allow {
            return true;
        }
        self.status = format!("Pekerjaan lokal ditunda. {}", decision.reason);
        cx.notify();
        false
    }

    fn memory_open(&self) -> bool {
        self.memory.as_ref().is_some_and(|panel| panel.open)
    }

    fn prompt(&self, cx: &App) -> String {
        let value = if self.memory_open() {
            self.note_input.read(cx).value()
        } else if self.reminders.open {
            self.reminder_input.read(cx).value()
        } else {
            self.chat_input.read(cx).value()
        };
        value.trim().to_owned()
    }

    fn set_chat_draft(&self, text: String, cx: &mut Context<Self>) {
        self.set_line_input(self.chat_input.clone(), text, cx);
    }

    fn set_line_input(
        &self,
        input: gpui::Entity<InputState>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                input.update(cx, |state, cx| state.set_value(text, window, cx));
            });
        });
    }

    fn set_note_draft(&self, text: String, cx: &mut Context<Self>) {
        let handle = self.window_handle;
        let input = self.note_input.clone();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                input.update(cx, |state, cx| state.set_value(text, window, cx));
            });
        });
    }
    fn move_focus(&self, reverse: bool, window: &mut Window, cx: &mut App) {
        let chat_input_focus = self.chat_input.read(cx).focus_handle(cx);
        let note_focus = self.note_input.read(cx).focus_handle(cx);
        let reminder_focus = self.reminder_input.read(cx).focus_handle(cx);
        #[cfg(windows)]
        let engine_controls_visible = self.backend == DesktopBackend::LlamaCpp && !self.gaming;
        #[cfg(not(windows))]
        let engine_controls_visible = false;
        let mut controls = self
            .memory
            .as_ref()
            .map(|panel| panel.focus_order(&note_focus))
            .unwrap_or_default();
        if self.reminders.open {
            controls = self.reminders.focus_order(
                &reminder_focus,
                &self.run_focus,
                engine_controls_visible,
            );
        } else if !self.memory_open() {
            if self.chat.is_some() {
                controls.push(self.reminders.nav_focus());
            }
            if let Some(chat) = &self.chat {
                controls.extend([&chat.reading_focus, &chat.copy_focus, &chat.reset_focus]);
                if !chat.reading {
                    controls.push(&self.voice_toggle);
                }
            }
            if !self.chat.as_ref().is_some_and(|chat| chat.reading) {
                controls.extend([&chat_input_focus, &self.run_focus]);
                if let Some(panel) = &self.memory {
                    controls.push(panel.recall_focus());
                }
                if self.voice_open {
                    controls.extend(self.voice.focus_order());
                }
            }
            if self
                .chat
                .as_ref()
                .is_some_and(|chat| chat.history.is_empty() && chat.pending_prompt.is_none())
            {
                controls.extend(self.shell.shortcut_focus_order());
            }
            if let Some(approval) = self.local.focus_order() {
                controls.extend(approval);
            }
        }
        if self.chat.is_some() && !self.shell.compact() {
            if !self.memory_open() && !self.reminders.open {
                controls.extend(self.shell.focus_order());
            }
        } else if self.shell.compact() {
            controls.retain(|focus| {
                *focus == &chat_input_focus
                    || *focus == &self.run_focus
                    || *focus == &self.voice_toggle
                    || ((self.voice_open || self.voice.active())
                        && self
                            .voice
                            .focus_order()
                            .any(|voice_focus| voice_focus == *focus))
                    || self
                        .local
                        .focus_order()
                        .is_some_and(|actions| actions.contains(focus))
            });
            controls.push(self.shell.compact_focus());
        }
        if self.sidebar_visible(window) {
            controls.insert(0, self.sidebar_chat_focus());
        }
        if self.chat.is_some() && !self.shell.compact() {
            if let Some(page) = self.shell.page() {
                controls.clear();
                if page == blue_shell::WorkspacePage::Engine {
                    controls.extend(self.reminders.engine_focus_order(engine_controls_visible));
                } else if page == blue_shell::WorkspacePage::Settings {
                    controls.extend(self.shell.core_focus_order());
                    controls.extend(self.voice.focus_order());
                } else if page == blue_shell::WorkspacePage::Agents
                    && let Some(preview) = &self.hybrid_preview
                {
                    controls.extend(preview.focus_order());
                }
                controls.extend(&self.shell.page_foci()[..5]);
            } else if !self.memory_open() && !self.reminders.open {
                controls.extend(&self.shell.page_foci()[..4]);
                controls.push(&self.shell.page_foci()[5]);
            }
        }
        if let Some(index) = controls.iter().position(|handle| handle.is_focused(window)) {
            let step = if reverse { controls.len() - 1 } else { 1 };
            let next = controls[(index + step) % controls.len()];
            self.voice.reveal_input_option(next);
            next.focus(window, cx);
        } else {
            controls
                .first()
                .unwrap_or(&&chat_input_focus)
                .focus(window, cx);
        }
    }

    fn chat_action(&mut self, memory: Vec<String>, cx: &mut Context<Self>) {
        if self.hybrid_live_in_flight() {
            return;
        }
        #[cfg(windows)]
        self.recover_failed_candidate(cx);
        #[cfg(windows)]
        if self.reminders.engine_transitioning() {
            return;
        }
        #[cfg(windows)]
        if self.closing {
            return;
        }
        if self.voice.active() || self.reminders.open {
            return;
        }
        let prompt = self.prompt(cx);
        if self.pending.is_none() && self.handle_local(&prompt, cx) {
            return;
        }
        if self.chat.is_none() {
            return;
        }
        if self.pending.is_some() {
            if let Some(chat) = &mut self.chat {
                chat.cancelled = true;
            }
            #[cfg(windows)]
            if let Some(session) = &self.warm_session {
                session.stop();
            }
            self.status = "Jawaban dibatalkan. Menunggu engine berhenti bekerja.".into();
            cx.notify();
            return;
        }
        if prompt.is_empty() || prompt.len() > MAX_PROMPT_BYTES {
            self.status = InferenceError::InvalidInput.to_string();
            cx.notify();
            return;
        }
        if self.backend == DesktopBackend::Essential {
            self.status = "Essential aktif. Perintah lokal seperti /jam tersedia.".into();
            cx.notify();
            return;
        }
        if !self.admit(WorkClass::Heavy, cx) {
            return;
        }
        let chat = self.chat.as_mut().expect("chat mode stays fixed");
        let used_memory = !memory.is_empty();
        let request = ChatRequest {
            prompt: prompt.clone(),
            history: chat
                .history
                .iter()
                .filter(|entry| !entry.local_only)
                .map(|entry| entry.turn.clone())
                .collect(),
            memory,
        };
        let executor = cx.background_executor();
        let backend = self.backend;
        let sent_at = Instant::now();
        #[cfg(windows)]
        if backend == DesktopBackend::LlamaCpp
            && self
                .warm_session
                .as_ref()
                .is_some_and(WarmSession::is_closed)
        {
            self.warm_session = None;
        }
        let result =
            launch().and_then(|worker| match backend {
                #[cfg(windows)]
                DesktopBackend::LlamaCpp => {
                    if self.warm_session.is_none() {
                        self.warm_session = Some(worker.warm_llama_session(
                            self.context_profile,
                            self.model_selection,
                            self.engine_version,
                        )?);
                    }
                    let answer = self
                        .warm_session
                        .as_ref()
                        .ok_or(InferenceError::Worker)?
                        .send(request)?;
                    Ok(executor
                        .spawn(async move { answer.await.unwrap_or(Err(InferenceError::Busy)) }))
                }
                DesktopBackend::Lu => worker.chat(request).map(|task| {
                    executor.spawn(async move { task.await.unwrap_or(Err(InferenceError::Worker)) })
                }),
                DesktopBackend::Essential => Err(InferenceError::ManagedEnginePaused),
            });
        let task = match result {
            Ok(task) => task,
            Err(error) => {
                self.status = error.to_string();
                cx.notify();
                return;
            }
        };
        chat.cancelled = false;
        chat.pending_prompt = Some(prompt.clone());
        chat.scroll.scroll_to_bottom();
        self.clear_memory_preview();
        self.set_chat_draft(String::new(), cx);
        self.status = match backend {
            #[cfg(windows)]
            DesktopBackend::LlamaCpp => "Menyiapkan model dan jawaban lokal…",
            _ => "Menunggu jawaban lokal…",
        }
        .into();
        self.pending = Some(cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(task) = view.pending.take() {
                    task.detach();
                }
                let chat = view.chat.as_mut().expect("chat mode stays fixed");
                chat.pending_prompt = None;
                view.status = match (chat.cancelled, result) {
                    (_, Err(InferenceError::Uncertain)) => InferenceError::Uncertain.to_string(),
                    (true, _) => "Jawaban dibatalkan.".into(),
                    (false, Ok(answer)) => {
                        let follow_reply =
                            chat.scroll.max_offset().y + chat.scroll.offset().y <= px(72.);
                        if chat.history.len() == 8 {
                            chat.history.remove(0);
                        }
                        chat.history.push(ChatEntry {
                            local_only: used_memory,
                            elapsed: Some(sent_at.elapsed()),
                            turn: ChatTurn {
                                user: prompt,
                                assistant: answer.text,
                            },
                        });
                        if follow_reply {
                            chat.scroll.scroll_to_bottom();
                        }
                        if answer.truncated {
                            "Jawaban mencapai batas keluaran.".into()
                        } else {
                            view.backend.ready().into()
                        }
                    }
                    (false, Err(error)) => {
                        if view.prompt(cx).is_empty() {
                            view.set_chat_draft(prompt, cx);
                        }
                        error.to_string()
                    }
                };
                #[cfg(windows)]
                view.recover_failed_candidate(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.reminders.open {
            self.add_reminder(cx);
            return;
        }
        if self.chat.is_some() {
            self.chat_action(Vec::new(), cx);
            return;
        }
        if self.pending.take().is_some() {
            self.status = "Uji dibatalkan.".into();
        } else {
            let request = SmokeRequest {
                text: self.chat_input.read(cx).value().to_string(),
            };
            let executor = cx.background_executor().clone();
            let timer = executor.timer(Duration::from_millis(750));
            let work = executor.spawn(async move {
                timer.await;
                request.run()
            });
            self.status = "Worker berjalan…".into();
            self.pending = Some(cx.spawn(async move |view, cx| {
                let result = work.await;
                let _ = view.update(cx, |view, cx| {
                    if let Some(task) = view.pending.take() {
                        task.detach();
                    }
                    view.status = result.to_string();
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pending = self.pending.is_some();
        let action = if self.reminders.open {
            "Tambah pengingat"
        } else {
            match (self.chat.as_ref(), pending) {
                (Some(chat), true) if chat.cancelled => "Menunggu engine",
                (Some(_), true) => "Batalkan jawaban",
                (Some(_), false) => "Kirim",
                (None, true) => "Batalkan uji",
                (None, false) => "Jalankan uji",
            }
        };
        let memory_open = self.memory_open();
        let reminders_open = self.reminders.open;
        let chat_open = !memory_open && !reminders_open;
        let reading = chat_open && self.chat.as_ref().is_some_and(|chat| chat.reading);
        let confirming = self.memory.as_ref().is_some_and(MemoryPanel::confirming);
        let label = if reminders_open {
            "Waktu WIB | Judul pengingat"
        } else if memory_open {
            "Isi catatan"
        } else if self.chat.is_some() {
            "Pesan"
        } else {
            "Teks uji"
        };
        let sidebar = self.sidebar_visible(window);
        let workspace_page = self.shell.page();
        let inspector =
            self.inspector_visible() && workspace_page != Some(blue_shell::WorkspacePage::System);
        let content = div()
            .flex_1()
            .h_full()
            .min_w_0()
            .bg(rgb(0x080f24))
            .text_color(rgb(0xf1f3f6))
            .font_family("Segoe UI Variable")
            .px_5()
            .py_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .flex_shrink_0()
                    .child(if reminders_open {
                        "Pengingat dan status"
                    } else if memory_open {
                        "Memory FAIRY"
                    } else if self.chat.is_some() {
                        "Chat"
                    } else {
                        "Uji desktop FAIRY"
                    }),
            )
            .when(
                inspector && window.viewport_size().width < px(1120.),
                |layout| layout.child(self.blue_inspector()),
            )
            .when(self.chat.is_some(), |layout| {
                layout.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .flex_shrink_0()
                        .gap_2()
                        .when(
                            !sidebar && !self.shell.compact() && !reminders_open,
                            |row| row.child(self.memory_navigation(window, cx)),
                        )
                        .when(!sidebar && !self.shell.compact() && !memory_open, |row| {
                            row.child(self.reminder_navigation(window, cx))
                        })
                        .when(chat_open && !reading, |row| {
                            let label = if self.voice_open {
                                "Tutup kontrol suara"
                            } else {
                                "Kontrol suara"
                            };
                            row.child(
                                kit_button("voice-disclosure", label, &self.voice_toggle)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.voice_open = !view.voice_open;
                                        cx.notify();
                                    }))
                                    .on_key_down(cx.listener(
                                        |view, event: &gpui::KeyDownEvent, _, cx| {
                                            if !event.is_held
                                                && matches!(
                                                    event.keystroke.key.as_str(),
                                                    "enter" | "space"
                                                )
                                            {
                                                view.voice_open = !view.voice_open;
                                                cx.stop_propagation();
                                                cx.notify();
                                            }
                                        },
                                    )),
                            )
                        }),
                )
            })
            .children(
                self.chat
                    .as_ref()
                    .filter(|_| chat_open && !self.shell.compact())
                    .map(|chat| {
                        let reading_label = if reading {
                            "Kembali ke chat"
                        } else {
                            "Fokus baca"
                        };
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                kit_button("reading-mode", reading_label, &chat.reading_focus)
                                    .on_click(cx.listener(|view, _, _, cx| view.toggle_reading(cx)))
                                    .on_key_down(cx.listener(
                                        |view, event: &gpui::KeyDownEvent, _, cx| {
                                            if !event.is_held
                                                && matches!(
                                                    event.keystroke.key.as_str(),
                                                    "enter" | "space"
                                                )
                                            {
                                                view.toggle_reading(cx);
                                                cx.stop_propagation();
                                            }
                                        },
                                    )),
                            )
                            .child(
                                kit_button("copy-answer", "Salin jawaban", &chat.copy_focus)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        if let Some(turn) =
                                            view.chat.as_ref().and_then(|chat| chat.history.last())
                                        {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                turn.turn.assistant.clone(),
                                            ));
                                            view.status = "Jawaban disalin.".into();
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                kit_button("reset-chat", "Sesi baru", &chat.reset_focus).on_click(
                                    cx.listener(|view, _, window, cx| {
                                        if view.pending.is_none()
                                            && !view.voice.active()
                                            && let Some(chat) = &mut view.chat
                                        {
                                            chat.history.clear();
                                            chat.reading = false;
                                            view.clear_memory_preview();
                                            view.set_chat_draft(String::new(), cx);
                                            view.status = view.backend.ready().into();
                                            view.chat_input
                                                .read(cx)
                                                .focus_handle(cx)
                                                .focus(window, cx);
                                            cx.notify();
                                        }
                                    }),
                                ),
                            )
                    }),
            )
            .when(memory_open, |layout| {
                layout.child(self.memory_body(window, cx))
            })
            .when(reminders_open, |layout| {
                layout.child(self.reminder_body(window, cx))
            })
            .children(self.chat.as_ref().filter(|_| chat_open).map(|chat| {
                let empty = chat.history.is_empty() && chat.pending_prompt.is_none();
                div()
                    .id("chat-history")
                    .flex_1()
                    .min_h_0()
                    .when(!empty, |history| {
                        history
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(0x344570))
                            .bg(rgb(0x101b38))
                            .p_4()
                    })
                    .flex()
                    .flex_col()
                    .track_scroll(&chat.scroll)
                    .overflow_y_scroll()
                    .when(
                        !empty
                            && chat.pending_prompt.is_none()
                            && (self.voice.active() || self.local.is_executing()),
                        |history| history.child(self.live_core(32., window)),
                    )
                    .when(empty, |history| {
                        history
                            .child(self.empty_chat(window))
                            .child(self.chat_shortcuts(cx))
                    })
                    .children(chat.history.iter().enumerate().map(|(index, entry)| {
                        let turn = &entry.turn;
                        let answer = format!("FAIRY · {}", turn.assistant);
                        div()
                            .w_full()
                            .max_w(px(820.))
                            .mx_auto()
                            .flex_shrink_0()
                            .pb_5()
                            .child(prompt_bubble(turn.user.clone()))
                            .child(
                                div()
                                    .id(("answer", index))
                                    .role(Role::Group)
                                    .aria_label(answer)
                                    .rounded_lg()
                                    .bg(rgb(0x18264a))
                                    .px_4()
                                    .py_3()
                                    .child(
                                        div()
                                            .pb_1()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(self.shell.avatar(28.))
                                            .text_sm()
                                            .text_color(rgb(0x8ee3db))
                                            .child("FAIRY"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(17.))
                                            .line_height(px(27.))
                                            .whitespace_normal()
                                            .child(turn.assistant.clone()),
                                    ),
                            )
                            .children(entry.elapsed.map(|elapsed| {
                                let label =
                                    format!("Dijawab dalam {:.1} detik", elapsed.as_secs_f64())
                                        .replace('.', ",");
                                div()
                                    .id(("answer-duration", index))
                                    .role(Role::Group)
                                    .aria_label(label.clone())
                                    .pt_1()
                                    .text_sm()
                                    .text_color(rgb(0xabb9c9))
                                    .when(!chat.cancelled, |indicator| {
                                        indicator.child(self.live_core(32., window))
                                    })
                                    .child(label)
                            }))
                    }))
                    .children(chat.pending_prompt.as_ref().map(|prompt| {
                        let label = if chat.cancelled {
                            "Membatalkan jawaban…"
                        } else {
                            "FAIRY sedang menyiapkan jawaban…"
                        };
                        div()
                            .w_full()
                            .max_w(px(820.))
                            .mx_auto()
                            .mt_auto()
                            .flex_shrink_0()
                            .child(prompt_bubble(prompt.clone()))
                            .child(
                                div()
                                    .id("chat-waiting")
                                    .role(Role::Group)
                                    .aria_label(label)
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_sm()
                                    .text_color(rgb(0xabb9c9))
                                    .when(
                                        self.motion
                                            && window.visibility().is_visible()
                                            && !chat.cancelled,
                                        |indicator| {
                                            indicator.children(
                                                [5., 9., 7.].into_iter().enumerate().map(
                                                    |(index, height)| {
                                                        div()
                                                            .w(px(3.))
                                                            .h(px(height))
                                                            .rounded_sm()
                                                            .bg(rgb(0x8ee3db))
                                                            .with_animation(
                                                                ("chat-wait-bar", index),
                                                                Animation::new(
                                                                    Duration::from_millis(550),
                                                                )
                                                                .repeat(),
                                                                move |bar, progress| {
                                                                    bar.h(px(height
                                                                    * (0.5 + 0.5 * (progress
                                                                        * std::f32::consts::TAU)
                                                                        .sin()
                                                                        .abs())))
                                                                },
                                                            )
                                                    },
                                                ),
                                            )
                                        },
                                    )
                                    .child(label),
                            )
                    }))
            }))
            .when(!confirming && !reading, |layout| {
                layout.child(label).child(
                    div()
                        .flex()
                        .items_stretch()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(if memory_open {
                            Textarea::new(&self.note_input)
                                .h(px(100.))
                                .aria_label(label)
                                .into_any_element()
                        } else {
                            let input = if reminders_open {
                                &self.reminder_input
                            } else {
                                &self.chat_input
                            };
                            KitInput::new(input)
                                .accessibility_id("fairy-composer")
                                .aria_label(label)
                                .into_any_element()
                        }))
                        .when(self.chat.is_some() && !memory_open, |row| {
                            row.child(
                                Button::new("run-worker")
                                    .primary()
                                    .label(action)
                                    .track_focus(&self.run_focus)
                                    .on_click(cx.listener(|view, _, _, cx| view.toggle(cx))),
                            )
                        }),
                )
            })
            .when(memory_open, |layout| {
                layout.child(self.memory_controls(window, cx))
            })
            .when(self.chat.is_none(), |layout| {
                use gpui_kit::component::button::{Button, ButtonVariants};
                layout.child(
                    Button::new("run-worker")
                        .primary()
                        .label(action)
                        .track_focus(&self.run_focus)
                        .on_click(cx.listener(|view, _, _, cx| view.toggle(cx))),
                )
            })
            .when(
                chat_open && !reading && !self.shell.compact() && self.chat.is_some(),
                |layout| layout.child(self.recall_controls(window, cx)),
            )
            .when(chat_open && self.local.focus_order().is_some(), |layout| {
                layout.child(self.local_approval(window, cx))
            })
            .when(
                chat_open && !reading && (self.voice_open || self.voice.active()),
                |layout| layout.child(self.voice_controls(window, cx)),
            )
            .child(
                div()
                    .id("worker-status")
                    .role(Role::Status)
                    .aria_label(self.status.clone())
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .text_sm()
                    .text_color(rgb(0xb7c5d6))
                    .when(
                        self.motion
                            && window.visibility().is_visible()
                            && ((pending && self.chat.is_none())
                                || self.voice.active()
                                || self.reminders.working()),
                        |status| {
                            status.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .children([6., 10., 8.].into_iter().enumerate().map(
                                        |(index, height)| {
                                            div()
                                                .w(px(3.))
                                                .h(px(height))
                                                .rounded_sm()
                                                .bg(rgb(0x67d8e8))
                                                .with_animation(
                                                    ("activity-bar", index),
                                                    Animation::new(Duration::from_millis(320)),
                                                    move |bar, progress| {
                                                        bar.h(px(height * (0.45 + 0.55 * progress)))
                                                    },
                                                )
                                        },
                                    )),
                            )
                        },
                    )
                    .child(div().min_w_0().child(self.status.clone())),
            );
        let workspace = div()
            .flex_1()
            .min_h_0()
            .flex()
            .bg(rgb(0x080f24))
            .when(sidebar, |root| {
                root.child(
                    div()
                        .w(px(216.))
                        .flex_shrink_0()
                        .bg(rgb(0x101b38))
                        .border_r_1()
                        .border_color(rgb(0x344570))
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(self.sidebar_chat(cx))
                        .when(workspace_page.is_none() && !reminders_open, |nav| {
                            nav.child(self.memory_navigation(window, cx))
                        })
                        .when(workspace_page.is_none() && !memory_open, |nav| {
                            nav.child(self.reminder_navigation(window, cx))
                        })
                        .when(!memory_open && !reminders_open, |nav| {
                            nav.child(self.workspace_navigation(true, cx))
                        }),
                )
            })
            .when_some(workspace_page, |root, page| {
                root.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_color(rgb(0xe6e8f3))
                        .when(!sidebar, |body| {
                            body.child(self.workspace_navigation(false, cx))
                        })
                        .child(self.workspace_page(page, window, cx))
                        .child(
                            div()
                                .id("workspace-status")
                                .role(Role::Status)
                                .aria_label(self.status.clone())
                                .child(self.status.clone()),
                        ),
                )
            })
            .when(workspace_page.is_none(), |root| {
                root.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .when(
                            !sidebar
                                && self.chat.is_some()
                                && !self.shell.compact()
                                && !memory_open
                                && !reminders_open,
                            |body| {
                                body.child(
                                    div()
                                        .px_5()
                                        .pt_3()
                                        .child(self.workspace_navigation(false, cx)),
                                )
                            },
                        )
                        .child(content),
                )
            })
            .when(
                inspector && window.viewport_size().width >= px(1120.),
                |root| {
                    root.child(
                        div()
                            .w(px(280.))
                            .flex_shrink_0()
                            .bg(rgb(0x101b38))
                            .border_l_1()
                            .border_color(rgb(0x344570))
                            .p_3()
                            .child(self.blue_inspector()),
                    )
                },
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .tab_group()
            .on_action(cx.listener(|view, _: &Tab, window, cx| view.move_focus(false, window, cx)))
            .on_action(
                cx.listener(|view, _: &TabPrev, window, cx| view.move_focus(true, window, cx)),
            )
            .when(self.chat.is_some(), |shell| {
                shell.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .flex_shrink_0()
                        .gap_3()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(0x344570))
                        .bg(rgb(0x101b38))
                        .text_color(rgb(0xe6e8f3))
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("FAIRY"))
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .text_color(rgb(0x929dd9))
                                .child(self.backend.heading()),
                        )
                        .when(chat_open && workspace_page.is_none(), |bar| {
                            bar.child(self.shell_controls(cx))
                        }),
                )
            })
            .child(workspace)
    }
}

fn main() {
    let backend = if std::env::args_os().any(|arg| arg == "--essential") {
        DesktopBackend::Essential
    } else if std::env::args_os().any(|arg| arg == "--legacy-lu") {
        DesktopBackend::Lu
    } else {
        #[cfg(windows)]
        {
            DesktopBackend::LlamaCpp
        }
        #[cfg(not(windows))]
        {
            DesktopBackend::Lu
        }
    };
    let smoke = std::env::args_os().any(|arg| arg == "--smoke");
    let hybrid_mock = std::env::args_os().any(|arg| arg == "--hybrid-mock");
    let hybrid_live = !hybrid_mock
        && !smoke
        && !std::env::args_os().any(|arg| arg == "--essential" || arg == "--gaming")
        && std::env::args_os().any(|arg| arg == "--hybrid-live");
    let gaming = std::env::args_os().any(|arg| arg == "--gaming");
    #[cfg(windows)]
    let saved_profile = if smoke {
        Ok((ContextProfile::Balanced, ModelSelection::default()))
    } else {
        fairy_inference::load_engine_preferences()
    };
    #[cfg(windows)]
    let use_tray = !smoke && std::env::args_os().any(|arg| arg == "--tray");
    let scheduler_enabled =
        !smoke && !std::env::args_os().any(|arg| arg == "--no-reminder-scheduler");
    gpui_platform::application().run(move |cx: &mut App| {
        gpui_kit::init(cx);
        blue_shell::apply_theme(cx);
        cx.bind_keys([
            KeyBinding::new("tab", Tab, None),
            KeyBinding::new("shift-tab", TabPrev, None),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(
            None,
            if smoke {
                size(px(540.), px(320.))
            } else {
                size(px(1280.), px(800.))
            },
            cx,
        );
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("FAIRY".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: (!smoke).then(|| size(px(520.), px(500.))),
            ..Default::default()
        };
        let build = move |window: &mut Window, cx: &mut App| {
            #[cfg(windows)]
            let tray_unavailable = use_tray && !tray::install(window);
            #[cfg(not(windows))]
            let tray_unavailable = false;
            let desktop = cx.new(|cx| {
                let chat_input = {
                    let state =
                        cx.new(|cx| InputState::new(window, cx).placeholder("Tulis pesan…"));
                    cx.subscribe_in(&state, window, |view: &mut Desktop, _, event, _, cx| {
                        match event {
                            InputEvent::PressEnter { .. }
                                if view.pending.is_none()
                                    && !view.memory_open()
                                    && !view.reminders.open =>
                            {
                                view.toggle(cx)
                            }
                            InputEvent::Change => {
                                view.clear_memory_preview();
                                cx.notify();
                            }
                            _ => {}
                        }
                    })
                    .detach();
                    state.read(cx).focus_handle(cx).focus(window, cx);
                    state
                };
                let note_input = cx.new(|cx| TextareaState::new(window, cx));
                let reminder_input = cx.new(|cx| InputState::new(window, cx));
                if scheduler_enabled {
                    Desktop::start_reminder_scheduler(cx);
                }
                if !smoke {
                    Desktop::start_resource_sampling(cx);
                }
                Desktop {
                    run_focus: cx.focus_handle().tab_index(1).tab_stop(true),
                    chat_input,
                    note_input,
                    reminder_input,
                    window_handle: window.window_handle(),
                    status: if tray_unavailable {
                        "Tray Windows tidak tersedia."
                    } else if smoke {
                        "Siap."
                    } else if gaming {
                        "Siap • Gaming"
                    } else {
                        #[cfg(windows)]
                        if saved_profile.is_err() {
                            "Profil tersimpan gagal dibaca. Balanced aktif."
                        } else {
                            backend.ready()
                        }
                        #[cfg(not(windows))]
                        backend.ready()
                    }
                    .into(),
                    pending: None,
                    chat: (!smoke).then(|| Chat {
                        history: Vec::new(),
                        pending_prompt: None,
                        cancelled: false,
                        copy_focus: cx.focus_handle().tab_index(2).tab_stop(true),
                        reset_focus: cx.focus_handle().tab_index(3).tab_stop(true),
                        scroll: ScrollHandle::new(),
                        reading: false,
                        reading_focus: cx.focus_handle(),
                    }),
                    memory: (!smoke).then(|| MemoryPanel::new(cx)),
                    local: LocalTools::new(cx),
                    voice: VoicePanel::new(window, cx),
                    voice_open: false,
                    voice_toggle: cx.focus_handle(),
                    reminders: ReminderPanel::new(cx),
                    motion: !smoke && !gaming && fairy_platform::animations_enabled(),
                    governor: ResourceGovernor::default(),
                    gaming,
                    backend,
                    shell: blue_shell::Shell::new(cx),
                    hybrid_preview: (hybrid_mock || hybrid_live)
                        .then(|| hybrid_preview::HybridPreview::new(cx, hybrid_live)),
                    #[cfg(windows)]
                    warm_session: None,
                    #[cfg(windows)]
                    context_profile: saved_profile.unwrap_or_default().0,
                    #[cfg(windows)]
                    model_selection: saved_profile.unwrap_or_default().1,
                    #[cfg(windows)]
                    engine_version: EngineVersion::default(),
                    #[cfg(windows)]
                    closing: false,
                }
            });
            #[cfg(windows)]
            {
                let desktop = desktop.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    desktop
                        .update(cx, |view, cx| {
                            if view.hybrid_live_in_flight() {
                                view.status =
                                    "Tunggu pengiriman 9Router selesai sebelum keluar.".into();
                                cx.notify();
                                return false;
                            }
                            if view.closing {
                                return false;
                            }
                            let Some(session) = view.warm_session.take() else {
                                return true;
                            };
                            view.closing = true;
                            view.status = "Melepas model lokal…".into();
                            cx.notify();
                            cx.spawn(async move |_, cx| {
                                let _ = session.finish().await;
                                cx.update(|app| app.quit());
                            })
                            .detach();
                            false
                        })
                        .unwrap_or(true)
                });
            }
            desktop
        };
        gpui_kit::open_window(options, cx, build).detach_and_log_err(cx);
        cx.activate(true);
    });
}
