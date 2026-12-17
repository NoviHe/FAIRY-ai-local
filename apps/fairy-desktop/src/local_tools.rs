use fairy_platform::{Outcome, PendingAction};
use gpui::{App, Context, FocusHandle, Role, Window, div, prelude::*, px, rgb};

use crate::{ChatEntry, ChatTurn, Desktop};

pub(super) struct LocalTools {
    busy: bool,
    action: Option<(String, PendingAction)>,
    confirm: FocusHandle,
    deny: FocusHandle,
}

impl LocalTools {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            busy: false,
            action: None,
            confirm: cx.focus_handle(),
            deny: cx.focus_handle(),
        }
    }

    pub(super) fn blocks_navigation(&self) -> bool {
        self.busy || self.action.is_some()
    }

    pub(super) fn is_executing(&self) -> bool {
        self.busy
    }

    pub(super) fn focus_order(&self) -> Option<[&FocusHandle; 2]> {
        self.action.as_ref().map(|_| [&self.confirm, &self.deny])
    }
}

impl Desktop {
    pub(super) fn handle_local(&mut self, prompt: &str, cx: &mut Context<Self>) -> bool {
        if self.local.blocks_navigation() {
            self.status = "Selesaikan tool lokal yang sedang aktif.".into();
            cx.notify();
            return true;
        }
        let command = match fairy_platform::parse(prompt) {
            Ok(None) => return false,
            Err(error) => {
                self.status = error.to_string();
                cx.notify();
                return true;
            }
            Ok(Some(command)) => command,
        };
        let prompt = prompt.to_owned();
        self.set_chat_draft(String::new(), cx);
        self.clear_memory_preview();
        self.local.busy = true;
        self.status = "Menjalankan tool lokal…".into();
        let job = cx
            .background_executor()
            .spawn(async move { fairy_platform::run(command) });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |view, cx| {
                view.local.busy = false;
                match result {
                    Ok(Outcome::Output(output)) => view.tool_result(prompt, output),
                    Ok(Outcome::Approval(action)) => {
                        let expires = action.expires_at();
                        view.local.action = Some((prompt, action));
                        view.status = "Menunggu persetujuan tool lokal (120 detik).".into();
                        let timer = cx
                            .background_executor()
                            .timer(expires.saturating_duration_since(std::time::Instant::now()));
                        cx.spawn(async move |view, cx| {
                            timer.await;
                            let _ = view.update(cx, |view, cx| {
                                if view
                                    .local
                                    .action
                                    .as_ref()
                                    .is_some_and(|(_, action)| action.expires_at() == expires)
                                {
                                    view.local.action = None;
                                    view.status = "Persetujuan tool lokal kedaluwarsa.".into();
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }
                    Err(error) => view.status = error.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        true
    }

    fn confirm_local_action(&mut self, approved: bool, cx: &mut Context<Self>) {
        let Some((prompt, action)) = self.local.action.take() else {
            return;
        };
        if !approved {
            self.status = "Aksi lokal ditolak.".into();
            cx.notify();
            return;
        }
        self.local.busy = true;
        self.status = "Menjalankan aksi lokal…".into();
        let job = cx
            .background_executor()
            .spawn(async move { action.confirm() });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |view, cx| {
                view.local.busy = false;
                match result {
                    Ok(output) => view.tool_result(prompt, output),
                    Err(error) => view.status = error.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn tool_result(&mut self, user: String, assistant: String) {
        if let Some(chat) = &mut self.chat {
            if chat.history.len() == 8 {
                chat.history.remove(0);
            }
            chat.history.push(ChatEntry {
                elapsed: None,
                turn: ChatTurn { user, assistant },
                local_only: true,
            });
            chat.scroll.scroll_to_item(chat.history.len() - 1);
        }
        self.status = "Tool lokal selesai.".into();
    }

    pub(super) fn local_approval(
        &self,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some((_, action)) = &self.local.action else {
            return div();
        };
        let text = action.preview().to_owned();
        let button = |id: &'static str, text: &'static str, focus: &FocusHandle| {
            crate::kit_button(id, text, focus)
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id("tool-confirm-preview")
                    .role(Role::Group)
                    .aria_label(text.clone())
                    .max_h(px(110.))
                    .overflow_y_scroll()
                    .p_2()
                    .bg(rgb(0x313244))
                    .child(text),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("tool-approve", "Konfirmasi aksi lokal", &self.local.confirm)
                            .on_click(
                                cx.listener(|view, _, _, cx| view.confirm_local_action(true, cx)),
                            ),
                    )
                    .child(
                        button("tool-deny", "Tolak aksi lokal", &self.local.deny).on_click(
                            cx.listener(|view, _, _, cx| view.confirm_local_action(false, cx)),
                        ),
                    ),
            )
    }
}
