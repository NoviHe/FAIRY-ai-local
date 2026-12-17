use gpui::Focusable;
use std::path::PathBuf;

use fairy_inference::{MAX_MEMORY_BYTES, MAX_MEMORY_SNIPPETS};
use fairy_memory::{Error, Memory, MemoryStore};
use gpui::{App, Context, FocusHandle, Role, Window, div, prelude::*, px, rgb};

use crate::Desktop;

struct Preview {
    prompt: String,
    snippets: Vec<String>,
}

#[derive(Clone)]
enum Change {
    Add(String),
    Edit(Memory, String),
    Delete(Memory),
}

impl Change {
    fn description(&self) -> String {
        match self {
            Self::Add(text) => format!("Tambah catatan\n{text}"),
            Self::Edit(old, new) => format!(
                "Ubah catatan #{}\nSebelum: {}\nSesudah: {new}",
                old.id, old.content
            ),
            Self::Delete(note) => format!("Hapus catatan #{}\n{}", note.id, note.content),
        }
    }
}

enum Job {
    List(Option<i64>),
    Search(String),
    Apply(Change),
}

enum ResultData {
    Rows(Vec<Memory>),
    Preview(Preview),
    Applied(Option<Vec<Memory>>),
}

pub(super) struct MemoryPanel {
    pub(super) open: bool,
    busy: bool,
    rows: Vec<Memory>,
    row_foci: Vec<FocusHandle>,
    selected: Option<Memory>,
    change: Option<Change>,
    preview: Option<Preview>,
    nav: FocusHandle,
    find: FocusHandle,
    save: FocusHandle,
    delete: FocusHandle,
    clear: FocusHandle,
    page: FocusHandle,
}

impl MemoryPanel {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            open: false,
            busy: false,
            rows: Vec::new(),
            row_foci: Vec::new(),
            selected: None,
            change: None,
            preview: None,
            nav: cx.focus_handle(),
            find: cx.focus_handle(),
            save: cx.focus_handle(),
            delete: cx.focus_handle(),
            clear: cx.focus_handle(),
            page: cx.focus_handle(),
        }
    }

    pub(super) fn focus_order<'a>(&'a self, input: &'a FocusHandle) -> Vec<&'a FocusHandle> {
        let mut controls = vec![&self.nav];
        if self.open {
            controls.extend(self.row_foci.iter());
            if !self.confirming() {
                controls.push(input);
            }
            controls.extend([&self.save, &self.delete, &self.clear, &self.page]);
        }
        controls
    }

    pub(super) fn confirming(&self) -> bool {
        self.change.is_some()
    }

    pub(super) fn recall_focus(&self) -> &FocusHandle {
        &self.find
    }
}

pub(super) fn project_database() -> Result<PathBuf, Error> {
    let exe = std::env::current_exe()?;
    exe.ancestors()
        .skip(1)
        .find(|parent| parent.join("AGENTS.md").is_file() && parent.join("Cargo.toml").is_file())
        .map(|root| root.join("data").join("memory.db"))
        .ok_or(Error::Invalid("Lokasi memory FAIRY tidak ditemukan."))
}

fn execute(job: Job) -> Result<ResultData, Error> {
    let db = MemoryStore::open(&project_database()?)?;
    match job {
        Job::List(cursor) => Ok(ResultData::Rows(db.list(cursor)?)),
        Job::Search(prompt) => {
            let snippets = bounded_snippets(db.recall(&prompt)?);
            Ok(ResultData::Preview(Preview { prompt, snippets }))
        }
        Job::Apply(change) => {
            let updated = match change {
                Change::Add(text) => {
                    db.add(&text)?;
                    true
                }
                Change::Edit(old, text) => db.update_if_unchanged(&old, &text)?,
                Change::Delete(old) => db.delete_if_unchanged(&old)?,
            };
            if !updated {
                return Err(Error::Invalid(
                    "Catatan sudah berubah. Muat ulang daftar sebelum melanjutkan.",
                ));
            }
            Ok(ResultData::Applied(db.list(None).ok()))
        }
    }
}

fn bounded_snippets(rows: Vec<Memory>) -> Vec<String> {
    let mut left = MAX_MEMORY_BYTES;
    rows.into_iter()
        .take(MAX_MEMORY_SNIPPETS)
        .map_while(|note| {
            let end = note
                .content
                .floor_char_boundary(left.min(note.content.len()));
            if end == 0 {
                return None;
            }
            left -= end;
            Some(note.content[..end].to_owned())
        })
        .collect()
}

impl Desktop {
    fn memory_task(&mut self, job: Job, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.memory else {
            return;
        };
        if panel.busy || self.pending.is_some() {
            return;
        }
        panel.busy = true;
        self.status = "Membaca memory lokal…".into();
        let work = cx.background_executor().spawn(async move { execute(job) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if matches!(&result, Ok(ResultData::Applied(_))) {
                    view.set_note_draft(String::new(), cx);
                }
                let current_prompt = view.prompt(cx);
                let panel = view.memory.as_mut().expect("memory panel stays available");
                panel.busy = false;
                if view.pending.is_some() {
                    return;
                }
                view.status = match result {
                    Ok(ResultData::Rows(rows)) => {
                        panel.load_rows(rows, cx);
                        if panel.rows.is_empty() {
                            "Tidak ada catatan di halaman ini.".into()
                        } else {
                            "Pilih catatan untuk melihat atau mengedit.".into()
                        }
                    }
                    Ok(ResultData::Preview(preview)) => {
                        if preview.prompt != current_prompt {
                            "Pesan berubah. Cari memory lagi.".into()
                        } else if preview.snippets.is_empty() {
                            "Tidak ada catatan yang cocok.".into()
                        } else {
                            panel.preview = Some(preview);
                            "Periksa preview sebelum mengirim ke model lokal.".into()
                        }
                    }
                    Ok(ResultData::Applied(rows)) => {
                        panel.change = None;
                        panel.selected = None;

                        if let Some(rows) = rows {
                            panel.load_rows(rows, cx);
                            "Perubahan memory tersimpan.".into()
                        } else {
                            "Perubahan memory tersimpan. Muat ulang daftar.".into()
                        }
                    }
                    Err(error) => {
                        panel.change = None;
                        error.to_string()
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn toggle_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.local.blocks_navigation() || self.voice.active() {
            return;
        }
        let Some(panel) = &mut self.memory else {
            return;
        };
        if panel.busy || self.pending.is_some() {
            return;
        }
        panel.open = !panel.open;
        panel.preview = None;
        panel.change = None;
        panel.selected = None;
        if panel.open {
            self.set_note_draft(String::new(), cx);
            self.memory_task(Job::List(None), cx);
            self.note_input.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            self.status = self.backend.ready().into();
            self.chat_input.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn select_memory(&mut self, note: Memory, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.memory else {
            return;
        };
        if panel.busy || panel.change.is_some() {
            return;
        }
        let content = note.content.clone();
        panel.selected = Some(note);
        self.set_note_draft(content, cx);
        self.note_input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn stage_memory_save(&mut self, cx: &mut Context<Self>) {
        let text = self.prompt(cx);
        let Some(panel) = &mut self.memory else {
            return;
        };
        if panel.busy {
            return;
        }
        if let Some(change) = panel.change.take() {
            self.memory_task(Job::Apply(change), cx);
            return;
        }
        if text.is_empty() || text.len() > 16_384 {
            self.status = "Catatan kosong atau melebihi 16 KiB.".into();
        } else {
            panel.change = Some(match panel.selected.clone() {
                Some(previous) => Change::Edit(previous, text),
                None => Change::Add(text),
            });
            self.status = "Tinjau perubahan sebelum menyimpan.".into();
        }
        cx.notify();
    }

    fn stage_memory_delete(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.memory else {
            return;
        };
        if !panel.busy
            && panel.change.is_none()
            && let Some(note) = panel.selected.clone()
        {
            panel.change = Some(Change::Delete(note));
            self.status = "Tinjau catatan sebelum menghapus.".into();
            cx.notify();
        }
    }

    fn reset_memory_draft(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.memory else {
            return;
        };
        if !panel.busy {
            if panel.change.take().is_none() {
                panel.selected = None;
                self.set_note_draft(String::new(), cx);
            }
            self.status = "Siap.".into();
            cx.notify();
        }
    }

    fn recall_action(&mut self, cx: &mut Context<Self>) {
        if self.local.blocks_navigation() || self.voice.active() {
            return;
        }
        let prompt = self.prompt(cx);
        let Some(panel) = &mut self.memory else {
            return;
        };
        if panel.busy || self.pending.is_some() {
            return;
        }
        if let Some(preview) = panel.preview.take()
            && preview.prompt == prompt
        {
            self.chat_action(preview.snippets, cx);
        } else if prompt.is_empty() {
            self.status = "Tulis pesan sebelum mencari memory.".into();
            cx.notify();
        } else {
            self.memory_task(Job::Search(prompt), cx);
        }
    }

    pub(super) fn clear_memory_preview(&mut self) {
        if let Some(panel) = &mut self.memory {
            panel.preview = None;
        }
    }

    pub(super) fn memory_navigation(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(panel) = &self.memory else {
            return div();
        };
        let label = if panel.open {
            "Kembali ke chat"
        } else {
            "Memory"
        };
        div().child(
            control("memory-nav", label, &panel.nav, window)
                .on_click(cx.listener(|view, _, window, cx| view.toggle_memory(window, cx))),
        )
    }

    pub(super) fn memory_body(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(panel) = &self.memory else {
            return div();
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .min_h_0()
            .flex_1()
            .child(
                div()
                    .id("memory-list")
                    .overflow_y_scroll()
                    .min_h_0()
                    .flex_1()
                    .children(panel.rows.iter().zip(&panel.row_foci).map(|(note, focus)| {
                        let label = format!(
                            "#{} {}",
                            note.id,
                            note.content.chars().take(90).collect::<String>()
                        );
                        let selected = note.clone();
                        control(("memory-row", note.id as usize), &label, focus, window).on_click(
                            cx.listener(move |view, _, window, cx| {
                                view.select_memory(selected.clone(), window, cx)
                            }),
                        )
                    })),
            )
            .children(panel.change.as_ref().map(|change| {
                let text = change.description();
                div()
                    .id("memory-confirm-preview")
                    .role(Role::Group)
                    .aria_label(text.clone())
                    .max_h(px(155.))
                    .overflow_y_scroll()
                    .bg(rgb(0x313244))
                    .p_2()
                    .child(text)
            }))
    }

    pub(super) fn memory_controls(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(panel) = &self.memory else {
            return div();
        };
        let save = if panel.change.is_some() {
            "Konfirmasi perubahan"
        } else {
            "Tinjau perubahan"
        };
        let clear = if panel.change.is_some() {
            "Batal perubahan"
        } else {
            "Catatan baru"
        };
        let page = if panel.rows.len() == 50 {
            "Halaman berikut"
        } else {
            "Muat ulang"
        };
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                control("memory-save", save, &panel.save, window)
                    .on_click(cx.listener(|view, _, _, cx| view.stage_memory_save(cx))),
            )
            .child(
                control("memory-delete", "Tinjau hapus", &panel.delete, window)
                    .on_click(cx.listener(|view, _, _, cx| view.stage_memory_delete(cx))),
            )
            .child(
                control("memory-clear", clear, &panel.clear, window)
                    .on_click(cx.listener(|view, _, _, cx| view.reset_memory_draft(cx))),
            )
            .child(
                control("memory-page", page, &panel.page, window).on_click(cx.listener(
                    |view, _, _, cx| {
                        let panel = view.memory.as_ref().expect("memory panel stays available");
                        if panel.change.is_none() {
                            let cursor = (panel.rows.len() == 50)
                                .then(|| panel.rows.last().map(|row| row.id))
                                .flatten();
                            view.memory_task(Job::List(cursor), cx);
                        }
                    },
                )),
            )
    }

    pub(super) fn recall_controls(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(panel) = &self.memory else {
            return div();
        };
        let prompt = self.prompt(cx);
        let preview = panel
            .preview
            .as_ref()
            .filter(|preview| preview.prompt == prompt);
        let label = if preview.is_some() {
            "Kirim dengan memory"
        } else {
            "Cari memory untuk pesan"
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(preview.map(|preview| {
                let text = preview.snippets.join("\n\n");
                div()
                    .id("memory-recall-preview")
                    .role(Role::Group)
                    .aria_label(text.clone())
                    .max_h(px(110.))
                    .overflow_y_scroll()
                    .bg(rgb(0x313244))
                    .p_2()
                    .child(text)
            }))
            .child(
                control("memory-find", label, &panel.find, window)
                    .on_click(cx.listener(|view, _, _, cx| view.recall_action(cx))),
            )
    }
}

impl MemoryPanel {
    fn load_rows(&mut self, rows: Vec<Memory>, cx: &App) {
        self.row_foci = rows.iter().map(|_| cx.focus_handle()).collect();
        self.rows = rows;
    }
}

fn control(
    id: impl Into<gpui::ElementId>,
    label: &str,
    focus: &FocusHandle,
    _window: &Window,
) -> gpui_kit::component::button::Button {
    crate::kit_button(id, label.to_owned(), focus)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_preview_caps_utf8_without_cutting_a_character() {
        let rows = ["猫".repeat(149), "😀".to_owned(), "x".to_owned()]
            .into_iter()
            .map(|content| Memory {
                id: 1,
                content,
                created_at: String::new(),
                updated_at: String::new(),
                source: "test".into(),
                consent: None,
            })
            .collect();
        let snippets = bounded_snippets(rows);
        assert_eq!(snippets.len(), 1);
        assert_eq!(snippets[0].len(), 447);
    }
}
