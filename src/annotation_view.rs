use super::{AuroraApp, OpenDocState};
use crate::{
    annotations::{Annotation, AnnotationAnchor, AnnotationKind, HighlightColor},
    pdf_engine::NormRect,
};
use gpui::{
    div, prelude::*, px, relative, rgb, AnyElement, Context, FontWeight, HighlightStyle, Rgba,
    SharedString, StrikethroughStyle, UnderlineStyle, Window,
};
use gpui_component::input::Input;
use std::ops::Range;

#[derive(Clone)]
pub(super) enum CloseTarget {
    Tab(String),
    Window,
}

impl CloseTarget {
    fn includes(&self, id: &str) -> bool {
        match self {
            Self::Tab(target) => target == id,
            Self::Window => true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AnnotationMenu {
    Highlight,
}

pub(super) struct NoteEditor {
    doc_id: String,
    index: Option<usize>,
    annotation: Annotation,
}

impl HighlightColor {
    pub(super) const OPTIONS: [Self; 4] = [Self::Yellow, Self::Green, Self::Blue, Self::Pink];

    pub(super) fn color(self) -> Rgba {
        rgb(match self {
            Self::Yellow => 0xf6cd44,
            Self::Green => 0x6bce80,
            Self::Blue => 0x6ebff4,
            Self::Pink => 0xf095bd,
        })
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Yellow => "黄",
            Self::Green => "绿",
            Self::Blue => "蓝",
            Self::Pink => "粉",
        }
    }
}

impl AnnotationKind {
    fn color(&self) -> Rgba {
        match self {
            Self::Highlight { color } => color.color(),
            Self::Underline => rgb(0x149986),
            Self::Strikethrough => rgb(0xd55a70),
            Self::Note { .. } => rgb(0x7772da),
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Highlight { .. } => "高亮",
            Self::Underline => "下划线",
            Self::Strikethrough => "删除线",
            Self::Note { .. } => "文字批注",
        }
    }

    fn note(&self) -> Option<&str> {
        match self {
            Self::Note { text } => Some(text),
            _ => None,
        }
    }

    pub(super) fn pdf_mark(&self, rect: NormRect, width: f32, height: f32) -> gpui::Div {
        let x = rect.x.clamp(0.0, 1.0);
        let y = rect.y.clamp(0.0, 1.0);
        let w = rect.w.clamp(0.0, 1.0 - x) * width;
        let h = rect.h.clamp(0.0, 1.0 - y) * height;
        let color = self.color();
        let (offset, mark_height, alpha) = match self {
            Self::Highlight { .. } => (0.0, h, 0.42),
            Self::Underline => (h * 0.90, (h * 0.09).clamp(1.0, 3.0), 0.9),
            Self::Strikethrough => (h * 0.49, (h * 0.09).clamp(1.0, 3.0), 0.9),
            Self::Note { .. } => (0.0, h, 0.21),
        };
        div()
            .absolute()
            .left(px(x * width))
            .top(px(y * height + offset))
            .w(px(w))
            .h(px(mark_height))
            .bg(Rgba { a: alpha, ..color })
            .when(matches!(self, Self::Note { .. }), |el| {
                el.border_b_1().border_color(color)
            })
    }

    pub(super) fn text_style(&self) -> HighlightStyle {
        let color = self.color();
        let mut style = HighlightStyle::default();
        match self {
            Self::Highlight { .. } => {
                style.background_color = Some(Rgba { a: 0.45, ..color }.into())
            }
            Self::Underline => {
                style.underline = Some(UnderlineStyle {
                    thickness: px(1.3),
                    color: Some(color.into()),
                    wavy: false,
                })
            }
            Self::Strikethrough => {
                style.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.3),
                    color: Some(color.into()),
                })
            }
            Self::Note { .. } => {
                style.background_color = Some(Rgba { a: 0.24, ..color }.into());
                style.underline = Some(UnderlineStyle {
                    thickness: px(1.3),
                    color: Some(color.into()),
                    wavy: true,
                });
            }
        }
        style
    }
}

/// StyledText requires ordered, non-overlapping ranges on UTF-8 boundaries.
pub(super) fn text_runs(
    text: &str,
    styles: impl IntoIterator<Item = (Range<usize>, HighlightStyle)>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let styles: Vec<_> = styles
        .into_iter()
        .filter(|(range, _)| !range.is_empty() && text.get(range.clone()).is_some())
        .collect();
    let mut endpoints: Vec<_> = styles
        .iter()
        .flat_map(|(range, _)| [range.start, range.end])
        .collect();
    endpoints.sort_unstable();
    endpoints.dedup();
    endpoints
        .windows(2)
        .filter_map(|pair| {
            let (start, end) = (pair[0], pair[1]);
            let style = styles
                .iter()
                .filter(|(range, _)| range.start <= start && range.end >= end)
                .map(|(_, style)| *style)
                .reduce(HighlightStyle::highlight)?;
            Some((start..end, style))
        })
        .collect()
}

impl AuroraApp {
    pub(super) fn annotation_overlay_open(&self) -> bool {
        self.note_editor.is_some() || self.annotation_close.is_some()
    }

    pub(super) fn annotation_draft_dirty(&self, id: &str, cx: &Context<Self>) -> bool {
        self.note_editor.as_ref().is_some_and(|editor| {
            editor.doc_id == id
                && editor.annotation.kind.note() != Some(self.note_input.read(cx).value().trim())
        })
    }

    pub(super) fn open_annotations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.annotation_list_open = true;
        self.annotation_menu = None;
        self.context_menu = None;
        self.set_ai_panel_hidden(true, cx);
        self.focus_handle.focus(window);
        cx.notify();
    }

    fn selected_annotation(&self, kind: AnnotationKind) -> Option<Annotation> {
        let (anchor, quote) = match self.active_doc()? {
            OpenDocState::Fixed { .. } => {
                let drag = self.pdf_selection.as_ref()?;
                let selection = drag.selection.as_ref()?;
                if selection.line_rects.is_empty() {
                    return None;
                }
                (
                    AnnotationAnchor::Pdf {
                        page: drag.page_number,
                        rects: selection.line_rects.clone(),
                    },
                    selection.text.trim(),
                )
            }
            OpenDocState::Epub { .. } => {
                let selection = self.epub_selection.as_ref()?;
                (
                    AnnotationAnchor::Epub {
                        chapter: selection.chapter_idx,
                        block: selection.block_idx,
                        start: selection.start,
                        end: selection.end,
                    },
                    selection.text.trim(),
                )
            }
        };
        if quote.is_empty() {
            return None;
        }
        Some(Annotation {
            anchor,
            quote: quote.to_owned(),
            kind,
        })
    }

    pub(super) fn annotate_selection(
        &mut self,
        kind: AnnotationKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(annotation) = self.selected_annotation(kind) else {
            return;
        };
        if annotation.kind.note().is_some() {
            self.edit_note(annotation, None, window, cx);
        } else if let Some(doc) = self.active_doc_mut() {
            doc.annotations_mut().items.push(annotation);
        }
        self.context_menu = None;
        self.annotation_menu = None;
        self.pdf_selection = None;
        self.epub_selection = None;
        self.annotation_message = None;
        cx.notify();
    }

    fn edit_note(
        &mut self,
        annotation: Annotation,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.active_doc() else { return };
        let doc_id = doc.id().to_owned();
        let text = annotation.kind.note().unwrap_or_default().to_owned();
        self.note_editor = Some(NoteEditor {
            doc_id,
            index,
            annotation,
        });
        self.note_input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.focus(window, cx);
        });
        self.annotation_message = None;
        cx.notify();
    }

    fn apply_note(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(editor) = &self.note_editor else {
            return Ok(());
        };
        let value = self.note_input.read(cx).value();
        let text = value.trim();
        if text.is_empty() {
            return Err("请输入批注内容。".into());
        }
        let Some(doc) = self.docs.iter_mut().find(|doc| doc.id() == editor.doc_id) else {
            return Err("批注对应的文档已关闭。".into());
        };
        let mut annotation = editor.annotation.clone();
        annotation.kind = AnnotationKind::Note {
            text: text.to_owned(),
        };
        let items = &mut doc.annotations_mut().items;
        if let Some(index) = editor.index {
            let Some(item) = items.get_mut(index) else {
                return Err("这条批注已删除。".into());
            };
            *item = annotation;
        } else {
            items.push(annotation);
        }
        self.note_editor = None;
        Ok(())
    }

    fn save_for(&mut self, target: &CloseTarget, cx: &mut Context<Self>) -> Result<(), String> {
        if self.note_editor.as_ref().is_some_and(|editor| {
            target.includes(&editor.doc_id) && self.annotation_draft_dirty(&editor.doc_id, cx)
        }) {
            self.apply_note(cx)?;
        }
        for doc in &mut self.docs {
            if target.includes(doc.id()) && doc.annotations().is_dirty() {
                doc.annotations_mut()
                    .save()
                    .map_err(|error| format!("无法保存《{}》的批注：{error}", doc.file_name()))?;
            }
        }
        Ok(())
    }

    pub(super) fn save_active_annotations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.annotation_close.is_some() {
            return;
        }
        self.annotation_menu = None;
        let Some(doc) = self.active_doc() else {
            return;
        };
        let id = doc.id().to_owned();
        let result = if let Some(error) = &doc.annotations().load_error {
            Err(format!("原有批注无法读取：{error}"))
        } else {
            self.save_for(&CloseTarget::Tab(id), cx)
        };
        self.annotation_message = Some(match result {
            Ok(()) => {
                if self.note_editor.is_none() {
                    self.focus_handle.focus(window);
                }
                "批注已保存。".into()
            }
            Err(error) => {
                if self.note_editor.is_none() {
                    self.open_annotations(window, cx);
                }
                error
            }
        });
        cx.notify();
    }

    fn prepare_close(&mut self, target: CloseTarget, cx: &mut Context<Self>) -> bool {
        if self.annotation_close.is_some() {
            return false;
        }
        if self.docs.iter().any(|doc| {
            target.includes(doc.id())
                && (doc.annotations().is_dirty() || self.annotation_draft_dirty(doc.id(), cx))
        }) {
            self.annotation_close = Some(target);
            self.annotation_menu = None;
            self.annotation_message = None;
            self.context_menu = None;
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn request_close_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.prepare_close(CloseTarget::Tab(id.to_owned()), cx) {
            self.close_doc_tab(id, cx);
        }
    }

    pub fn should_close_window(&mut self, cx: &mut Context<Self>) -> bool {
        self.prepare_close(CloseTarget::Window, cx)
    }

    fn finish_close(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.annotation_close.clone() else {
            return;
        };
        if save {
            if let Err(error) = self.save_for(&target, cx) {
                self.annotation_message = Some(error);
                cx.notify();
                return;
            }
        }
        self.annotation_close = None;
        match target {
            CloseTarget::Tab(id) => {
                if self
                    .note_editor
                    .as_ref()
                    .is_some_and(|editor| editor.doc_id == id)
                {
                    self.note_editor = None;
                }
                self.close_doc_tab(&id, cx);
            }
            CloseTarget::Window => window.remove_window(),
        }
    }

    pub(super) fn dismiss_annotation_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.annotation_close.take().is_some() {
            if self.note_editor.is_some() {
                self.note_input
                    .update(cx, |input, cx| input.focus(window, cx));
            }
        } else if self.note_editor.take().is_some() {
            self.focus_handle.focus(window);
        } else {
            return false;
        }
        self.annotation_message = None;
        cx.notify();
        true
    }

    pub(super) fn render_annotation_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.palette;
        let (title, body) = if let Some(target) = &self.annotation_close {
            let detail = match target {
                CloseTarget::Tab(id) => self
                    .docs
                    .iter()
                    .find(|doc| doc.id() == id)
                    .map(|doc| format!("《{}》有未保存的批注。", doc.file_name()))
                    .unwrap_or_else(|| "当前文档有未保存的批注。".into()),
                CloseTarget::Window => "部分打开的文档有未保存的批注。".into(),
            };
            (
                "保存批注？",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(detail)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(self.mini_btn(
                                "annotation-close-cancel",
                                "取消",
                                true,
                                cx.listener(|this, _, window, cx| {
                                    this.dismiss_annotation_overlay(window, cx);
                                }),
                            ))
                            .child(self.mini_btn(
                                "annotation-close-discard",
                                "不保存",
                                true,
                                cx.listener(|this, _, window, cx| {
                                    this.finish_close(false, window, cx)
                                }),
                            ))
                            .child(self.mini_btn(
                                "annotation-close-save",
                                "保存并关闭",
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.finish_close(true, window, cx)
                                }),
                            )),
                    )
                    .into_any_element(),
            )
        } else if let Some(editor) = &self.note_editor {
            (
                if editor.index.is_some() {
                    "编辑文字批注"
                } else {
                    "添加文字批注"
                },
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(self.annotation_quote(&editor.annotation.quote))
                    .child(Input::new(&self.note_input).bg(p.card_bg).h(px(100.0)))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(self.mini_btn(
                                "annotation-note-cancel",
                                "取消",
                                true,
                                cx.listener(|this, _, window, cx| {
                                    this.dismiss_annotation_overlay(window, cx);
                                }),
                            ))
                            .child(self.mini_btn(
                                "annotation-note-apply",
                                "应用批注",
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.annotation_message = this.apply_note(cx).err();
                                    if this.note_editor.is_none() {
                                        this.focus_handle.focus(window);
                                    }
                                    cx.notify();
                                }),
                            )),
                    )
                    .into_any_element(),
            )
        } else {
            return div().into_any_element();
        };

        div()
            .absolute()
            .inset_0()
            .occlude()
            .p(px(20.0))
            .bg(super::rgba_bg(15, 32, 39, 0.42))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(540.0))
                    .max_w_full()
                    .max_h(relative(0.88))
                    .rounded(px(14.0))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.card_bg)
                    .p(px(18.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(px(17.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(title),
                            )
                            .child(self.mini_btn(
                                "annotation-overlay-close",
                                "关闭",
                                true,
                                cx.listener(|this, _, window, cx| {
                                    this.dismiss_annotation_overlay(window, cx);
                                }),
                            )),
                    )
                    .when_some(self.annotation_message.clone(), |el, message| {
                        el.child(
                            div()
                                .text_size(px(13.0))
                                .text_color(p.soft_ink)
                                .child(message),
                        )
                    })
                    .child(body),
            )
            .into_any_element()
    }

    fn annotation_quote(&self, quote: &str) -> gpui::Div {
        let p = &self.palette;
        let mut excerpt: String = quote.chars().take(190).collect();
        if excerpt.len() < quote.len() {
            excerpt.push('…');
        }
        div()
            .pl(px(8.0))
            .border_l_2()
            .border_color(p.line)
            .text_size(px(13.0))
            .text_color(p.soft_ink)
            .child(excerpt)
    }

    pub(super) fn render_annotation_toolbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = &self.palette;
        let enabled = self
            .selected_annotation(AnnotationKind::Underline)
            .is_some();
        let highlight_menu_open = self
            .annotation_menu
            .is_some_and(|(open, _)| open == AnnotationMenu::Highlight);

        self.toolbar_group()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(1.0))
                    .child(self.toolbar_icon_btn(
                        "toolbar-highlight-btn",
                        "icons/phosphor-regular/highlighter.svg",
                        "黄色高亮",
                        false,
                        !enabled,
                        cx.listener(|this, _, window, cx| {
                            this.annotate_selection(
                                AnnotationKind::Highlight {
                                    color: HighlightColor::Yellow,
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(
                        div()
                            .id("annotation-highlight-menu")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(18.0))
                            .h(px(32.0))
                            .rounded(px(6.0))
                            .bg(if highlight_menu_open {
                                p.soft_accent
                            } else {
                                gpui::transparent_black().into()
                            })
                            .cursor_pointer()
                            .tooltip(move |window, cx| {
                                gpui_component::tooltip::Tooltip::new("选择高亮颜色")
                                    .build(window, cx)
                            })
                            .when(!highlight_menu_open, |el| {
                                let hover_bg = p.with_alpha(p.accent, 0.20);
                                el.hover(move |s| s.bg(hover_bg))
                            })
                            .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                                this.context_menu = None;
                                this.annotation_menu = if this
                                    .annotation_menu
                                    .is_some_and(|(open, _)| open == AnnotationMenu::Highlight)
                                {
                                    None
                                } else {
                                    Some((AnnotationMenu::Highlight, event.position().x))
                                };
                                cx.notify();
                            }))
                            .child(
                                gpui::svg()
                                    .flex_shrink_0()
                                    .size(px(12.0))
                                    .text_color(if highlight_menu_open {
                                        p.ink
                                    } else {
                                        p.soft_ink
                                    })
                                    .path("icons/phosphor-regular/caret-down.svg"),
                            ),
                    ),
            )
            .child(self.toolbar_icon_btn(
                "toolbar-underline-btn",
                "icons/phosphor-regular/text-underline.svg",
                "下划线",
                false,
                !enabled,
                cx.listener(|this, _, window, cx| {
                    this.annotate_selection(AnnotationKind::Underline, window, cx);
                }),
            ))
            .child(self.toolbar_icon_btn(
                "toolbar-note-btn",
                "icons/phosphor-regular/note-pencil.svg",
                "添加文字批注",
                false,
                !enabled,
                cx.listener(|this, _, window, cx| {
                    this.annotate_selection(
                        AnnotationKind::Note {
                            text: String::new(),
                        },
                        window,
                        cx,
                    );
                }),
            ))
    }

    pub(super) fn render_annotation_menu(
        &self,
        menu: AnnotationMenu,
        x: gpui::Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = &self.palette;
        let width = match menu {
            AnnotationMenu::Highlight => 120.0,
        };
        let left = (x - px(32.0)).clamp(
            px(8.0),
            (window.viewport_size().width - px(width + 8.0)).max(px(8.0)),
        );
        let enabled = self
            .selected_annotation(AnnotationKind::Underline)
            .is_some();
        div()
            .absolute()
            .top(px(super::title_height(window) + super::TOOLBAR_HEIGHT))
            .left(left)
            .w(px(width))
            .occlude()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(4.0))
            .rounded(px(8.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.line)
            .shadow_md()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(!enabled, |el| {
                el.child(
                    div()
                        .px(px(8.0))
                        .py(px(3.0))
                        .text_size(px(12.0))
                        .text_color(p.muted)
                        .child("请先选择文字"),
                )
            })
            .children(HighlightColor::OPTIONS.into_iter().enumerate().map(
                |(index, color)| {
                    let hover_bg = p.card_bg.blend(p.soft_accent);
                    div()
                        .id(("highlight-menu-color", index))
                        .w_full()
                        .h(px(26.0))
                        .px(px(8.0))
                        .rounded(px(5.0))
                        .bg(p.card_bg)
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(13.0))
                        .text_color(if enabled { p.ink } else { p.muted })
                        .child(
                            div()
                                .size(px(10.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(color.color()),
                        )
                        .child(format!("{}色", color.label()))
                        .when(enabled, |el| {
                            el.cursor_pointer()
                                .hover(move |el| el.bg(hover_bg))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.annotate_selection(
                                        AnnotationKind::Highlight { color },
                                        window,
                                        cx,
                                    );
                                }))
                        })
                        .when(!enabled, |el| el.opacity(0.55))
                },
            ))
    }

    pub(super) fn render_annotation_actions(&self, cx: &mut Context<Self>) -> gpui::Div {
        let enabled = self
            .selected_annotation(AnnotationKind::Underline)
            .is_some();
        div()
            .px(px(5.0))
            .py(px(4.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(self.render_markup_actions(enabled, cx))
            .child(self.annotation_button(
                "annotation-note",
                "文字批注",
                None,
                AnnotationKind::Note {
                    text: String::new(),
                },
                enabled,
                cx,
            ))
    }

    fn render_markup_actions(&self, enabled: bool, cx: &mut Context<Self>) -> gpui::Div {
        let p = &self.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.soft_ink)
                            .child("高亮"),
                    )
                    .child(self.button_group(HighlightColor::OPTIONS.into_iter().enumerate().map(
                        |(index, color)| {
                            self.annotation_button(
                                ("annotation-highlight", index),
                                color.label(),
                                Some(color.color()),
                                AnnotationKind::Highlight { color },
                                enabled,
                                cx,
                            )
                        },
                    ))),
            )
            .child(div().flex().items_center().gap(px(4.0)).child(
                self.annotation_button(
                    "annotation-underline",
                    "下划线",
                    None,
                    AnnotationKind::Underline,
                    enabled,
                    cx,
                ),
            ))
    }

    fn annotation_button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: &'static str,
        swatch: Option<Rgba>,
        kind: AnnotationKind,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = &self.palette;
        div()
            .id(id.into())
            .h(px(24.0))
            .px(px(7.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .when(swatch.is_none(), |el| {
                el.rounded(px(5.0)).border_1().border_color(p.line)
            })
            .text_size(px(12.0))
            .text_color(if enabled { p.ink } else { p.muted })
            .when_some(swatch, |el, color| {
                el.child(div().size(px(9.0)).rounded_full().bg(color))
            })
            .child(label)
            .when(enabled, |el| {
                el.cursor_pointer()
                    .hover(|el| el.bg(p.soft_accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.annotate_selection(kind.clone(), window, cx);
                    }))
            })
            .when(!enabled, |el| el.opacity(0.55))
    }

    pub(super) fn render_annotations_panel(
        &self,
        maximized: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = &self.palette;
        let doc_meta = self.active_doc().map(|doc| {
            let annotations = doc.annotations();
            (annotations.items.len(), annotations.is_dirty())
        });

        div()
            .flex_1()
            .min_w(px(300.0))
            .h_full()
            .min_h_0()
            .bg(p.webview_bg)
            .when(!cfg!(target_os = "macos"), |el| {
                el.rounded_br(super::frame_radius(maximized))
            })
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(38.0))
                    .flex_shrink_0()
                    .px(px(12.0))
                    .bg(p.chrome_bg)
                    .border_b_1()
                    .border_color(p.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                gpui::svg()
                                    .flex_shrink_0()
                                    .size(px(14.0))
                                    .text_color(p.accent)
                                    .path("icons/phosphor-regular/notebook.svg"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.ink)
                                    .child("批注列表"),
                            )
                            .when_some(doc_meta, |el, (count, dirty)| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(5.0))
                                        .bg(p.soft_accent)
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.accent)
                                        .child(if dirty {
                                            format!("{count} 条 · 未保存")
                                        } else {
                                            format!("{count} 条")
                                        }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when_some(self.annotation_message.clone(), |el, message| {
                                el.child(
                                    div()
                                        .max_w(px(160.0))
                                        .truncate()
                                        .text_size(px(11.5))
                                        .text_color(p.accent)
                                        .child(message),
                                )
                            })
                            .when(doc_meta.is_some(), |el| {
                                el.child(self.mini_btn(
                                    "save-annotations",
                                    "保存批注",
                                    false,
                                    cx.listener(|this, _, window, cx| {
                                        this.save_active_annotations(window, cx)
                                    }),
                                ))
                            })
                            .child(self.toolbar_icon_btn(
                                "close-annotations-panel",
                                "icons/close.svg",
                                "关闭批注面板",
                                false,
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.annotation_list_open = false;
                                    this.annotation_message = None;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .p(px(14.0))
                    .flex()
                    .flex_col()
                    .child(if self.active_doc().is_some() {
                        self.render_annotation_list(cx)
                    } else {
                        div()
                            .my_auto()
                            .p(px(18.0))
                            .rounded(px(12.0))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.line)
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.ink)
                                    .child("暂无打开的文档"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(p.soft_ink)
                                    .text_center()
                                    .child("打开文档后可查看与管理批注。"),
                            )
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    fn render_annotation_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(doc) = self.active_doc() else {
            return div().into_any_element();
        };
        let p = &self.palette;
        let annotations = doc.annotations();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(px(10.0))
            .child(
                div()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(p.soft_ink)
                    .child(doc.file_name().to_owned()),
            )
            .when_some(annotations.load_error.clone(), |el, error| {
                el.child(
                    div()
                        .text_size(px(13.0))
                        .text_color(p.soft_ink)
                        .child(format!("批注读取失败：{error}")),
                )
            })
            .when(annotations.items.is_empty(), |el| {
                el.child(
                    div()
                        .py(px(22.0))
                        .text_size(px(14.0))
                        .text_color(p.muted)
                        .child("选中文字后可通过顶部批注栏或右键菜单添加批注。"),
                )
            })
            .child(
                div()
                    .id("annotation-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .children(
                        annotations
                            .items
                            .iter()
                            .enumerate()
                            .map(|(index, annotation)| {
                                let anchor = annotation.anchor.clone();
                                let location = match &anchor {
                                    AnnotationAnchor::Pdf { page, .. } => format!("第 {page} 页"),
                                    AnnotationAnchor::Epub { chapter, .. } => {
                                        format!("第 {} 章", chapter + 1)
                                    }
                                };
                                div()
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .rounded(px(7.0))
                                    .bg(p.card_bg)
                                    .border_1()
                                    .border_color(p.line)
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .text_size(px(12.0))
                                                    .child(
                                                        div()
                                                            .size(px(8.0))
                                                            .rounded_full()
                                                            .bg(annotation.kind.color()),
                                                    )
                                                    .child(format!(
                                                        "{} · {location}",
                                                        annotation.kind.label()
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .gap(px(5.0))
                                                    .child(self.mini_btn(
                                                        ("annotation-locate", index),
                                                        "定位",
                                                        true,
                                                        cx.listener(move |this, _, _, cx| {
                                                            match anchor {
                                                                AnnotationAnchor::Pdf {
                                                                    page,
                                                                    ..
                                                                } => {
                                                                    this.jump_to_pdf_page(page, cx)
                                                                }
                                                                AnnotationAnchor::Epub {
                                                                    chapter,
                                                                    ..
                                                                } => this.jump_to_epub_chapter(
                                                                    chapter, cx,
                                                                ),
                                                            }
                                                        }),
                                                    ))
                                                    .when(annotation.kind.note().is_some(), |el| {
                                                        let note = annotation.clone();
                                                        el.child(self.mini_btn(
                                                            ("annotation-edit", index),
                                                            "编辑",
                                                            true,
                                                            cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.edit_note(
                                                                        note.clone(),
                                                                        Some(index),
                                                                        window,
                                                                        cx,
                                                                    )
                                                                },
                                                            ),
                                                        ))
                                                    })
                                                    .child(self.mini_btn(
                                                        ("annotation-delete", index),
                                                        "删除",
                                                        true,
                                                        cx.listener(move |this, _, _, cx| {
                                                            if let Some(doc) = this.active_doc_mut()
                                                            {
                                                                if index
                                                                    < doc.annotations().items.len()
                                                                {
                                                                    doc.annotations_mut()
                                                                        .items
                                                                        .remove(index);
                                                                }
                                                            }
                                                            this.annotation_message = None;
                                                            cx.notify();
                                                        }),
                                                    )),
                                            ),
                                    )
                                    .child(self.annotation_quote(&annotation.quote))
                                    .when_some(annotation.kind.note(), |el, note| {
                                        el.child(
                                            div()
                                                .text_size(px(14.0))
                                                .child(SharedString::from(note.to_owned())),
                                        )
                                    })
                            }),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_epub_styles_keep_decorations_and_use_whole_utf8_characters() {
        let underline = AnnotationKind::Underline.text_style();
        let color = AnnotationKind::Highlight {
            color: HighlightColor::Pink,
        }
        .text_style();
        let runs = text_runs("甲乙丙", [(0..6, underline), (3..9, color), (1..2, color)]);
        assert_eq!(
            runs,
            vec![
                (0..3, underline),
                (3..6, underline.highlight(color)),
                (6..9, color)
            ]
        );
    }
}
