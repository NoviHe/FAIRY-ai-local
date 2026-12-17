use std::time::Instant;

use fairy_core::hybrid::{
    DataClass, DispatchResult, ExternalConsent, ExternalQueue, ExternalRequest, ExternalSession,
    LocalFallback, Mode, OwnedExternalConsent, Provider, ProviderFailure, Recovery,
    dispatch_next_async,
};
use fairy_inference::nine_router::{ContractError, FAIRY_MODEL, TEXT_SCOPE, TextRoute};
use gpui::{App, Context, FocusHandle, IntoElement, Role, div, prelude::*};

use crate::{Desktop, kit_button};

struct Review {
    text: String,
    payload: Vec<u8>,
}

pub(super) struct HybridPreview {
    session: Option<ExternalSession>,
    review: Option<Review>,
    status: &'static str,
    foci: [FocusHandle; 4],
    live: bool,
    locked: bool,
    answer: Option<String>,
    reconciliation_detail: Option<String>,
}

impl HybridPreview {
    pub(super) fn new(cx: &App, live: bool) -> Self {
        Self {
            session: Some(ExternalSession::default()),
            review: None,
            status: if live {
                "9Router live. Tinjau setiap tugas sebelum mengirim."
            } else {
                "Simulasi lokal 9Router siap."
            },
            foci: std::array::from_fn(|_| cx.focus_handle()),
            live,
            locked: false,
            answer: None,
            reconciliation_detail: None,
        }
    }

    pub(super) fn focus_order(&self) -> &[FocusHandle] {
        if self.locked {
            &self.foci[3..]
        } else if self.review.is_some() {
            &self.foci[1..3]
        } else if self.session.is_some() && !self.locked {
            &self.foci[..1]
        } else {
            &[]
        }
    }
}

impl Desktop {
    pub(super) fn hybrid_live_enabled(&self) -> bool {
        self.hybrid_preview
            .as_ref()
            .is_some_and(|preview| preview.live)
    }

    pub(super) fn hybrid_live_in_flight(&self) -> bool {
        self.hybrid_preview
            .as_ref()
            .is_some_and(|preview| preview.live && preview.session.is_none() && !preview.locked)
    }

    pub(super) fn hybrid_preview_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div().when_some(self.hybrid_preview.as_ref(), |panel, preview| {
            panel
                .flex()
                .flex_col()
                .gap_2()
                .py_3()
                .child(
                    div()
                        .id("hybrid-preview-status")
                        .role(Role::Status)
                        .aria_label(preview.status)
                        .child(preview.status),
                )
                .when_some(preview.answer.clone(), |panel, answer| {
                    panel.child(div().id("hybrid-live-answer").role(Role::Group)
                        .aria_label(answer.clone()).whitespace_normal().child(answer))
                })
                .when(preview.locked, |panel| {
                    panel
                        .when_some(preview.reconciliation_detail.clone(), |panel, detail| {
                            panel.child(div().whitespace_normal().child(detail))
                        })
                        .child(kit_button("hybrid-reconciliation", "Periksa status rekonsiliasi", &preview.foci[3])
                            .on_click(cx.listener(|view, _, _, cx| view.refresh_hybrid_reconciliation(cx))))
                })
                .when(preview.review.is_none() && preview.session.is_some() && !preview.locked, |panel| {
                    panel.child(
                        kit_button("hybrid-preview", "Tinjau draf chat", &preview.foci[0])
                            .on_click(cx.listener(|view, _, _, cx| view.review_hybrid_draft(cx))),
                    )
                })
                .when_some(preview.review.as_ref(), |panel, review| {
                    panel
                        .child(format!("Tujuan {} · {FAIRY_MODEL}", if preview.live { "9Router live" } else { "simulasi" }))
                        .child("Teks saja · maksimal 512 token · setujui hanya jika draf ini data publik")
                        .when(preview.live, |panel| panel.child("Pengiriman ini dapat memakai kuota upstream. Biaya tidak diketahui."))
                        .child(div().id("hybrid-reviewed-text").role(Role::Group)
                            .aria_label(review.text.clone()).whitespace_normal().child(review.text.clone()))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    kit_button(
                                        "hybrid-approve",
                                        if preview.live { "Kirim data publik ke 9Router" } else { "Setujui sebagai data publik" },
                                        &preview.foci[1],
                                    )
                                    .on_click(
                                        cx.listener(|view, _, _, cx| {
                                            view.approve_hybrid_preview(cx)
                                        }),
                                    ),
                                )
                                .child(
                                    kit_button("hybrid-deny", if preview.live { "Batalkan pengiriman" } else { "Tolak simulasi" }, &preview.foci[2])
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            if let Some(preview) = view.hybrid_preview.as_mut() {
                                                preview.review = None;
                                                preview.status = if preview.live { "Pengiriman dibatalkan sebelum submit." } else { "Simulasi ditolak." };
                                                cx.notify();
                                            }
                                        })),
                                ),
                        )
                })
        })
    }

    fn review_hybrid_draft(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self
            .hybrid_preview
            .as_mut()
            .filter(|preview| preview.session.is_some() && !preview.locked)
        else {
            return;
        };
        let text = self.chat_input.read(cx).value().to_string();
        match TextRoute::default().preview_payload(&text) {
            Ok(payload) => {
                preview.review = Some(Review { text, payload });
                preview.status = if preview.live {
                    "Menunggu persetujuan pengiriman."
                } else {
                    "Menunggu persetujuan simulasi."
                };
            }
            Err(ContractError::SensitiveText) => {
                preview.review = None;
                preview.status = "Draf diblokir karena memuat pola data sensitif.";
            }
            Err(_) => {
                preview.review = None;
                preview.status = "Isi draf chat dengan teks maksimal 8 KiB.";
            }
        }
        cx.notify();
    }

    fn refresh_hybrid_reconciliation(&mut self, cx: &mut Context<Self>) {
        let work = cx
            .background_executor()
            .spawn(async { fairy_inference::nine_router::reconciliation_status() });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                let Some(preview) = view.hybrid_preview.as_mut().filter(|preview| preview.locked) else { return; };
                match result {
                    Ok(Some(job)) => preview.reconciliation_detail = Some(format!(
                        "ID upaya {} · mulai Unix {} · periksa catatan terminal gateway untuk model {}.",
                        job.id, job.started_unix_seconds, FAIRY_MODEL
                    )),
                    Err(_) => preview.reconciliation_detail =
                        Some("Slot masih aktif atau catatannya tidak dapat diverifikasi.".into()),
                    Ok(None) => {
                        if let Some(session) = preview.session.take() {
                            let mut queue = ExternalQueue::from_session(session);
                            if let Some(job) = queue.uncertain_job() {
                                let _ = queue.reconcile(job);
                            }
                            preview.session = Some(queue.into_session());
                            preview.locked = false;
                            preview.status = "Slot 9Router bersih. Tinjau draf baru untuk mengirim.";
                            preview.reconciliation_detail = None;
                        } else {
                            preview.reconciliation_detail = Some("Slot sudah bersih. Buka ulang FAIRY untuk memulihkan worker.".into());
                        }
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    fn approve_hybrid_preview(&mut self, cx: &mut Context<Self>) {
        if self.pending.is_some()
            || self.voice.active()
            || self.reminders.working()
            || !self.admit(fairy_core::WorkClass::Optional, cx)
        {
            if let Some(preview) = self.hybrid_preview.as_mut() {
                preview.status = "Resource Governor menunda pekerjaan 9Router.";
                cx.notify();
            }
            return;
        }
        let Some(preview) = self.hybrid_preview.as_mut() else {
            return;
        };
        if preview.live {
            self.approve_live_hybrid(cx);
            return;
        }
        let Some(review) = preview.review.take() else {
            return;
        };
        let Some(session) = preview.session.take() else {
            return;
        };
        let approved_at = Instant::now();
        preview.status = "Simulasi sedang berjalan.";
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let mut queue = ExternalQueue::from_session(session);
            let request = ExternalRequest {
                provider: Provider::NineRouter,
                destination: FAIRY_MODEL,
                scope: TEXT_SCOPE,
                payload: &review.payload,
                data_class: DataClass::Public,
            };
            let enqueued = ExternalConsent::approve(Mode::Hybrid, request, approved_at)
                .map_err(fairy_core::hybrid::QueueError::Consent)
                .and_then(|grant| queue.enqueue(grant));
            let result = match enqueued {
                Ok(()) => {
                    dispatch_next_async(
                        &mut queue,
                        Mode::Hybrid,
                        Instant::now(),
                        LocalFallback::Defer,
                        |approved| async {
                            let bytes = TextRoute::default()
                                .authorize_payload(approved)
                                .map_err(|_| ProviderFailure::InvalidRequestBeforeSubmit)?;
                            if bytes != review.payload {
                                return Err(ProviderFailure::InvalidRequestBeforeSubmit);
                            }
                            Ok("OK")
                        },
                    )
                    .await
                }
                Err(error) => Err(error),
            };
            (queue.into_session(), result)
        });
        cx.spawn(async move |view, cx| {
            let (session, result) = work.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(preview) = view.hybrid_preview.as_mut() {
                    preview.session = Some(session);
                    preview.status = match result {
                        Ok(Some(DispatchResult::Completed { response: "OK", .. })) => {
                            "Simulasi selesai. Jawaban OK."
                        }
                        Err(fairy_core::hybrid::QueueError::BudgetExhausted) => {
                            "Batas simulasi sesi tercapai."
                        }
                        _ => "Pengiriman simulasi ditolak.",
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn approve_live_hybrid(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self
            .hybrid_preview
            .as_mut()
            .filter(|preview| !preview.locked && preview.session.is_some())
        else {
            return;
        };
        let Some(review) = preview.review.take() else {
            return;
        };
        let Ok(worker) = fairy_inference::launch() else {
            preview.status = "Worker 9Router tidak tersedia.";
            cx.notify();
            return;
        };
        let Ok(consent) = OwnedExternalConsent::approve(
            Mode::Hybrid,
            Provider::NineRouter,
            FAIRY_MODEL,
            TEXT_SCOPE,
            review.payload,
            DataClass::Public,
            Instant::now(),
        ) else {
            preview.status = "Persetujuan ditolak.";
            cx.notify();
            return;
        };
        let session = preview.session.take().expect("session checked");
        preview.answer = None;
        preview.status = "Menunggu hasil dari 9Router…";
        let task = worker.dispatch_nine_router(session, consent);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                let Some(preview) = view.hybrid_preview.as_mut() else { return; };
                preview.status = match result {
                    Ok((session, result)) => {
                        preview.session = Some(session);
                        match result {
                            Ok(Some(DispatchResult::Completed { response, .. })) => {
                                preview.answer = Some(response.text);
                                if response.truncated {
                                    "9Router memberi jawaban terpotong."
                                } else {
                                    "Jawaban 9Router diterima."
                                }
                            }
                            Ok(Some(DispatchResult::Failed { recovery: Recovery::Reconcile, .. }))
                            | Err(fairy_core::hybrid::QueueError::ReconciliationRequired) => {
                                preview.locked = true;
                                "Hasil 9Router belum pasti. Periksa log gateway sebelum rekonsiliasi."
                            }
                            Err(fairy_core::hybrid::QueueError::BudgetExhausted) => "Batas pengiriman sesi tercapai.",
                            _ => "9Router gagal. Chat lokal tetap tersedia.",
                        }
                    }
                    Err(_) => {
                        preview.locked = true;
                        "Worker terputus. Periksa status 9Router sebelum rekonsiliasi."
                    }
                };
                cx.notify();
            });
        }).detach();
    }
}
