//! Legal documents sheet ↔ core `legal`.

use std::time::Duration;

use demar_vpn_core::legal::{DocChunk, LegalDocument};
use slint::{ComponentHandle, ModelRc, SharedString, StyledText, VecModel, Weak};

use crate::win32;
use crate::{AppWindow, DocBlock};

fn document_title(doc: LegalDocument) -> SharedString {
    match doc {
        LegalDocument::Terms => demar_vpn_core::i18n::t("Terms of use").into(),
        LegalDocument::Privacy => demar_vpn_core::i18n::t("Privacy").into(),
    }
}

fn styled_from_md(md: &str) -> StyledText {
    StyledText::from_markdown(md).unwrap_or_else(|_| StyledText::from_plain_text(md))
}

fn styled_plain(s: &str) -> StyledText {
    StyledText::from_plain_text(s)
}

fn styled_heading(text: &str) -> StyledText {
    styled_from_md(&format!("**{text}**"))
}

fn document_blocks(md: &str) -> ModelRc<DocBlock> {
    let empty = StyledText::default();
    let empty_s = SharedString::default();
    let items: Vec<DocBlock> = demar_vpn_core::legal::chunks(md)
        .into_iter()
        .map(|chunk| match chunk {
            DocChunk::Text(text) => DocBlock {
                kind: 0,
                plain: text.clone().into(),
                body: styled_from_md(&text),
                body2: empty.clone(),
                plain2: empty_s.clone(),
                header: false,
            },
            DocChunk::TableRow { header, col0, col1 } => {
                let (a, b) = if header {
                    (styled_heading(&col0), styled_heading(&col1))
                } else {
                    (styled_plain(&col0), styled_plain(&col1))
                };
                DocBlock {
                    kind: 1,
                    body: a,
                    body2: b,
                    plain: col0.into(),
                    plain2: col1.into(),
                    header,
                }
            }
            DocChunk::Rule => DocBlock {
                kind: 2,
                body: empty.clone(),
                body2: empty.clone(),
                plain: empty_s.clone(),
                plain2: empty_s.clone(),
                header: false,
            },
            DocChunk::Heading { level, text } => DocBlock {
                kind: 2 + level as i32,
                plain: text.clone().into(),
                body: styled_heading(&text),
                body2: empty.clone(),
                plain2: empty_s.clone(),
                header: false,
            },
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn doc_still_open(ui_weak: &Weak<AppWindow>) -> bool {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let ui_weak = ui_weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        let open = ui_weak
            .upgrade()
            .map(|ui| ui.get_document_open())
            .unwrap_or(false);
        let _ = tx.send(open);
    });
    rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
}

fn load_document_async(ui_weak: Weak<AppWindow>, doc: LegalDocument) {
    if let Some(ui) = ui_weak.upgrade() {
        ui.set_document_state(0);
        ui.set_document_blocks(ModelRc::new(VecModel::<DocBlock>::default()));
        ui.set_document_title(document_title(doc));
        ui.set_document_open(true);
    }
    std::thread::spawn(move || {
        loop {
            match demar_vpn_core::legal::load(doc) {
                Ok(md) => {
                    let ui_weak = ui_weak.clone();
                    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                        if !ui.get_document_open() {
                            return;
                        }
                        ui.set_document_blocks(document_blocks(&md));
                        ui.set_document_state(1);
                    });
                    return;
                }
                Err(e) => {
                    demar_vpn_core::app_log::append(&format!("[docs] load failed, retry: {e}"));
                    std::thread::sleep(Duration::from_millis(1500));
                    if !doc_still_open(&ui_weak) {
                        return;
                    }
                }
            }
        }
    });
}

pub fn wire(ui: &AppWindow) {
    {
        let ui_weak = ui.as_weak();
        ui.on_documents_clicked(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_documents_open(true);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_documents_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_documents_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_document_picked(move |i| {
            let Some(doc) = LegalDocument::from_index(i) else { return };
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_documents_open(false);
            }
            load_document_async(ui_weak.clone(), doc);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_document_back(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_document_open(false);
                ui.set_document_state(0);
                ui.set_document_blocks(ModelRc::new(VecModel::<DocBlock>::default()));
                ui.set_document_title(SharedString::default());
            }
        });
    }
    {
        ui.on_document_link(move |url| {
            win32::open_url(url.as_str());
        });
    }
    {
        ui.on_clipboard_ensure(move |plain| {
            win32::ensure_clipboard_text(plain.as_str());
        });
    }
}
