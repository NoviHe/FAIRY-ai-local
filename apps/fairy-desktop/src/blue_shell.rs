use gpui::{
    App, Context, FocusHandle, IntoElement, Pixels, Role, Size, Window, div, prelude::*, px, rgb,
    size,
};

use crate::core_avatar::{CoreState, core};
use crate::{Desktop, kit_button};
use gpui_kit::component::button::ButtonVariants;

pub(super) fn apply_theme(cx: &mut App) {
    use gpui_kit::component::{Theme, ThemeMode};
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.colors.background = rgb(0x080f24).into();
        theme.colors.foreground = rgb(0xe6e8f3).into();
        theme.colors.border = rgb(0x344570).into();
        theme.colors.primary = rgb(0x313bff).into();
        theme.colors.primary_foreground = rgb(0xffffff).into();
        theme.colors.ring = rgb(0x316cff).into();
    });
}

pub(super) struct Shell {
    avatar: Option<std::path::PathBuf>,
    custom_avatar: bool,
    preview: CoreState,
    animate_avatar: bool,
    core_foci: [FocusHandle; 7],
    collapsed: bool,
    inspector: bool,
    restore_size: Option<Size<Pixels>>,
    sidebar_focus: FocusHandle,
    inspector_focus: FocusHandle,
    compact_focus: FocusHandle,
    chat_focus: FocusHandle,
    shortcut_foci: [FocusHandle; 2],
    page: Option<WorkspacePage>,
    page_foci: [FocusHandle; 6],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WorkspacePage {
    Agents,
    System,
    Engine,
    Settings,
}

impl WorkspacePage {
    fn label(self) -> &'static str {
        match self {
            Self::Agents => "Agents",
            Self::System => "System",
            Self::Engine => "AI Engine",
            Self::Settings => "Settings",
        }
    }
}

impl Shell {
    pub(super) fn new(cx: &App) -> Self {
        let avatar = fairy_platform::workspace_root()
            .ok()
            .and_then(|workspace| {
                workspace
                    .parent()
                    .map(|root| root.join("assets/fairy-avatar.png"))
            })
            .filter(|path| path.is_file());
        let custom_avatar = avatar
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .is_some_and(|bytes| bytes != include_bytes!("../../../assets/fairy-avatar.png"));
        Self {
            avatar,
            custom_avatar,
            collapsed: false,
            preview: CoreState::Idle,
            animate_avatar: true,
            core_foci: std::array::from_fn(|_| cx.focus_handle()),
            inspector: true,
            restore_size: None,
            sidebar_focus: cx.focus_handle(),
            inspector_focus: cx.focus_handle(),
            compact_focus: cx.focus_handle(),
            chat_focus: cx.focus_handle(),
            shortcut_foci: std::array::from_fn(|_| cx.focus_handle()),
            page: None,
            page_foci: std::array::from_fn(|_| cx.focus_handle()),
        }
    }

    pub(super) fn compact(&self) -> bool {
        self.restore_size.is_some()
    }

    pub(super) fn page(&self) -> Option<WorkspacePage> {
        self.page
    }

    pub(super) fn page_foci(&self) -> &[FocusHandle] {
        &self.page_foci
    }

    pub(super) fn avatar(&self, pixels: f32) -> impl IntoElement {
        div()
            .size(px(pixels))
            .flex_shrink_0()
            .rounded_full()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .when_some(self.avatar.clone(), |badge, path| {
                badge.child(gpui::img(path).size_full())
            })
            .when(self.avatar.is_none(), |badge| {
                badge.bg(rgb(0x263973)).child("F")
            })
    }

    pub(super) fn core_focus_order(&self) -> impl Iterator<Item = &FocusHandle> {
        self.core_foci.iter()
    }

    fn core_icon(&self, pixels: f32, state: CoreState, motion: bool) -> impl IntoElement {
        if self.custom_avatar {
            if let Some(path) = self.avatar.clone() {
                return crate::core_avatar::custom_core(path, pixels, state, motion)
                    .into_any_element();
            }
            self.avatar(pixels).into_any_element()
        } else {
            core(pixels, state, motion).into_any_element()
        }
    }

    pub(super) fn compact_focus(&self) -> &FocusHandle {
        &self.compact_focus
    }

    pub(super) fn shortcut_focus_order(&self) -> impl Iterator<Item = &FocusHandle> {
        self.shortcut_foci.iter().filter(|_| !self.compact())
    }

    pub(super) fn focus_order(&self) -> [&FocusHandle; 3] {
        [
            &self.sidebar_focus,
            &self.inspector_focus,
            &self.compact_focus,
        ]
    }
}

impl Desktop {
    pub(super) fn workspace_navigation(
        &self,
        vertical: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use WorkspacePage::*;
        div()
            .flex()
            .when(vertical, |nav| nav.flex_col())
            .when(!vertical, |nav| nav.flex_wrap())
            .gap_2()
            .children(
                [Agents, System, Engine, Settings]
                    .into_iter()
                    .enumerate()
                    .map(|(index, page)| {
                        kit_button(
                            ("blue-workspace-route", index),
                            page.label(),
                            &self.shell.page_foci[index],
                        )
                        .when(vertical, |button| button.w_full())
                        .when(self.shell.page == Some(page), |button| button.primary())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if view.pending.is_none()
                                && !view.voice.active()
                                && !view.local.blocks_navigation()
                                && !view.reminders.working()
                                && !view.memory_open()
                                && !view.reminders.open
                            {
                                view.shell.page = Some(page);
                                cx.notify();
                            }
                        }))
                    }),
            )
            .when(
                self.shell.page.is_none() && !self.memory_open() && !self.reminders.open,
                |nav| {
                    nav.child(
                        kit_button(
                            "blue-automation-route",
                            "Automation",
                            &self.shell.page_foci[5],
                        )
                        .when(vertical, |button| button.w_full())
                        .on_click(
                            cx.listener(|view, _, window, cx| view.toggle_reminders(window, cx)),
                        ),
                    )
                    .when(vertical, |button| button.w_full())
                },
            )
            .when(self.shell.page.is_some(), |nav| {
                nav.child(
                    kit_button(
                        "blue-return-chat",
                        "Kembali ke Chat",
                        &self.shell.page_foci[4],
                    )
                    .on_click(cx.listener(|view, _, window, cx| {
                        if !view.voice.active() && !view.reminders.working() {
                            use gpui::Focusable;
                            view.shell.page = None;
                            view.chat_input.read(cx).focus_handle(cx).focus(window, cx);
                            cx.notify();
                        }
                    })),
                )
            })
    }

    pub(super) fn workspace_page(
        &self,
        page: WorkspacePage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let content = match page {
            WorkspacePage::Agents => div()
                .child(self.backend.heading())
                .children(["Codex CLI", "AGY", "9Router"].into_iter().enumerate().map(
                    |(index, provider)| {
                        let label = if provider == "9Router" && self.hybrid_live_enabled() {
                            "9Router · Izin per tugas".to_owned()
                        } else {
                            format!("{provider} · Belum tersedia pada build ini")
                        };
                        div()
                            .id(("blue-provider", index))
                            .role(Role::Group)
                            .aria_label(label.clone())
                            .child(label)
                    },
                ))
                .child(self.hybrid_preview_view(cx))
                .into_any_element(),
            WorkspacePage::System => div()
                .child(self.blue_inspector())
                .child(
                    self.reminders
                        .telemetry()
                        .map_or_else(|| "Menunggu pembacaan sensor…".into(), ToString::to_string),
                )
                .into_any_element(),
            WorkspacePage::Engine => self.engine_inventory_view(cx).into_any_element(),
            WorkspacePage::Settings => div()
                .child("Tampilan · FAIRY Blue")
                .child("Avatar · assets/fairy-avatar.png")
                .child(self.core_preview(window, cx))
                .child("Suara lokal")
                .child(self.voice_controls(window, cx))
                .into_any_element(),
        };
        div()
            .id("blue-workspace-page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_4()
            .rounded_md()
            .bg(rgb(0x101b38))
            .child(div().text_xl().pb_3().child(page.label()))
            .child(content)
    }
    fn core_motion(&self, window: &Window) -> bool {
        self.shell.animate_avatar
            && self.motion
            && window.visibility().is_visible()
            && window.is_window_active()
    }

    pub(super) fn live_core(&self, pixels: f32, window: &Window) -> impl IntoElement {
        let state = self.voice.core_state().unwrap_or_else(|| {
            if self.local.is_executing() {
                CoreState::Executing
            } else if self
                .chat
                .as_ref()
                .is_some_and(|chat| chat.pending_prompt.is_some() && !chat.cancelled)
            {
                CoreState::Thinking
            } else {
                CoreState::Idle
            }
        });
        self.shell
            .core_icon(pixels, state, self.core_motion(window))
    }

    fn core_preview(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .py_3()
            .child("Core State Preview")
            .child(
                self.shell
                    .core_icon(150., self.shell.preview, self.core_motion(window)),
            )
            .child(
                div().flex().flex_wrap().gap_2().children(
                    CoreState::ALL
                        .into_iter()
                        .enumerate()
                        .map(|(index, state)| {
                            kit_button(
                                ("core-preview", index),
                                state.label(),
                                &self.shell.core_foci[index],
                            )
                            .when(self.shell.preview == state, |button| button.primary())
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.shell.preview = state;
                                    cx.notify();
                                },
                            ))
                        }),
                ),
            )
            .child(
                kit_button(
                    "core-motion",
                    if self.shell.animate_avatar {
                        "Matikan animasi avatar"
                    } else {
                        "Aktifkan animasi avatar"
                    },
                    &self.shell.core_foci[6],
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.shell.animate_avatar = !view.shell.animate_avatar;
                    cx.notify();
                })),
            )
    }

    pub(super) fn empty_chat(&self, window: &Window) -> impl IntoElement {
        div()
            .w_full()
            .flex_shrink_0()
            .pt_5()
            .pb_3()
            .flex()
            .flex_col()
            .items_center()
            .child(self.live_core(if self.shell.compact() { 48. } else { 150. }, window))
            .child(
                div()
                    .pt_2()
                    .text_size(px(17.))
                    .line_height(px(20.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("Siap, Master."),
            )
            .child(
                div()
                    .text_sm()
                    .line_height(px(18.))
                    .text_color(rgb(0x929dd9))
                    .child(self.backend.hero_caption()),
            )
    }

    pub(super) fn chat_shortcuts(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div().when(!self.shell.compact(), |hero| {
            hero.child(
                div().flex().flex_wrap().gap_2().children(
                    [
                        ("Cek kondisi PC", "/status"),
                        ("Lihat file workspace", "/file"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (label, command))| {
                        kit_button(
                            ("blue-chat-shortcut", index),
                            label,
                            &self.shell.shortcut_foci[index],
                        )
                        .on_click(cx.listener(
                            move |view, _, window, cx| {
                                use gpui::Focusable;
                                view.set_chat_draft(command.to_owned(), cx);
                                view.clear_memory_preview();
                                view.chat_input.read(cx).focus_handle(cx).focus(window, cx);
                                cx.notify();
                            },
                        ))
                    }),
                ),
            )
        })
    }

    pub(super) fn sidebar_chat(&self, cx: &mut Context<Self>) -> impl IntoElement {
        kit_button("blue-chat-route", "Chat", &self.shell.chat_focus)
            .w_full()
            .when(
                self.shell.page.is_none() && !self.memory_open() && !self.reminders.open,
                |button| button.primary(),
            )
            .on_click(cx.listener(|view, _, window, cx| {
                if view.memory_open() {
                    view.toggle_memory(window, cx);
                } else if view.reminders.open {
                    view.toggle_reminders(window, cx);
                }
                if !view.memory_open()
                    && !view.reminders.open
                    && !view.reminders.working()
                    && !view.voice.active()
                {
                    view.shell.page = None;
                    use gpui::Focusable;
                    view.chat_input.read(cx).focus_handle(cx).focus(window, cx);
                    cx.notify();
                }
            }))
    }

    pub(super) fn sidebar_chat_focus(&self) -> &FocusHandle {
        &self.shell.chat_focus
    }
    pub(super) fn shell_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = self.shell.compact();
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .when(!compact, |row| {
                row.child(
                    kit_button("blue-sidebar-toggle", "Sidebar", &self.shell.sidebar_focus)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.shell.collapsed = !view.shell.collapsed;
                            cx.notify();
                        })),
                )
                .child(
                    kit_button(
                        "blue-inspector-toggle",
                        "Inspector",
                        &self.shell.inspector_focus,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.shell.inspector = !view.shell.inspector;
                        cx.notify();
                    })),
                )
            })
            .child(
                kit_button(
                    "blue-compact-toggle",
                    if compact {
                        "Kembali ke workspace"
                    } else {
                        "Compact Assistant"
                    },
                    &self.shell.compact_focus,
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    if view.memory_open() || view.reminders.open {
                        return;
                    }
                    if let Some(previous) = view.shell.restore_size.take() {
                        window.resize(previous);
                    } else {
                        if let Some(chat) = &mut view.chat {
                            chat.reading = false;
                        }
                        view.shell.restore_size = Some(window.viewport_size());
                        window.resize(size(px(560.), px(560.)));
                    }
                    cx.notify();
                })),
            )
    }

    pub(super) fn sidebar_visible(&self, window: &Window) -> bool {
        self.chat.is_some()
            && !self.shell.compact()
            && !self.shell.collapsed
            && window.viewport_size().width >= px(850.)
    }

    pub(super) fn inspector_visible(&self) -> bool {
        self.chat.is_some() && !self.shell.compact() && self.shell.inspector
    }

    pub(super) fn blue_inspector(&self) -> impl IntoElement {
        let sample = self.reminders.telemetry();
        let ram = sample.and_then(|sample| {
            let total = sample.memory_total_bytes?;
            Some((total.checked_sub(sample.memory_available_bytes?)?, total))
        });
        let vram = sample.and_then(|sample| {
            Some((
                sample.gpu_memory_used_bytes?,
                sample.gpu_memory_total_bytes?,
            ))
        });
        div()
            .id("blue-inspector")
            .role(Role::Group)
            .aria_label("Status lokal")
            .flex()
            .flex_col()
            .gap_3()
            .child(
                inspector_card("System")
                    .child(resource_meter("RAM terpakai", ram))
                    .child(resource_meter("VRAM terpakai", vram)),
            )
            .child(
                inspector_card("AI Engine")
                    .child(div().text_sm().child(self.backend.heading()))
                    .child(
                        div()
                            .text_sm()
                            .whitespace_normal()
                            .child(self.status.clone()),
                    ),
            )
    }
}

fn inspector_card(title: &'static str) -> gpui::Div {
    div()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x344570))
        .bg(rgb(0x18264a))
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
}

fn resource_meter(name: &'static str, sample: Option<(u64, u64)>) -> impl IntoElement {
    let sample = sample.filter(|&(used, total)| total > 0 && used <= total);
    let label = sample.map_or_else(
        || "N/A".to_owned(),
        |(used, total)| {
            format!(
                "{:.1} / {:.1} GiB",
                used as f64 / (1_u64 << 30) as f64,
                total as f64 / (1_u64 << 30) as f64
            )
        },
    );
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .justify_between()
                .text_sm()
                .child(name)
                .child(label),
        )
        .children(sample.map(|(used, total)| {
            div()
                .w_full()
                .h(px(6.))
                .rounded_full()
                .overflow_hidden()
                .bg(rgb(0x344570))
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(used as f32 / total as f32))
                        .bg(rgb(0x316cff)),
                )
        }))
}
