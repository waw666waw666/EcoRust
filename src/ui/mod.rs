//! Direct2D 主浮窗界面状态机、纯事件路由与命令模型。

pub mod layout;
pub mod lightbox;
pub mod renderer;
pub mod settings_ui;

use crate::{
    config::{AppConfig, PasteTrigger, UiStyle},
    model::{CategoryTab, ClipItem, ClipType, GroupCounts},
};

use self::{
    layout::{
        compute_context_menu_layout, compute_modal_layout, compute_virtual_list,
        ensure_index_visible, hit_test_main, HitZone, LayoutMetrics, VirtualListLayout,
    },
    lightbox::{LightboxAction, LightboxLayout, LightboxState},
};

/// 鼠标光标视觉类型（空白区保持普通箭头，可点项统一手型）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorKind {
    Arrow,
    Hand,
    IBeam,
}

/// 右键上下文菜单动作（对齐原版 EcoPaste v0.5.0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextMenuAction {
    Copy,
    PastePlain,
    Preview,
    ToggleFavorite,
    EditNote,
    OpenInBrowser,
    RunOcr,
    RevealFile,
    Delete,
}

/// 右键菜单打开态。
#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub item_index: usize,
    pub item_id: String,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub entries: Vec<(ContextMenuAction, &'static str, bool)>,
}

/// 删除确认浮层状态。
#[derive(Debug, Clone)]
pub struct DeleteConfirmState {
    pub item_id: String,
    pub preview: String,
}

/// 备注编辑浮层状态（配合原生子 EDIT 保证 100% 中文输入法体验）。
#[derive(Debug, Clone)]
pub struct NoteEditorState {
    pub item_id: String,
    pub initial_note: String,
}

/// 底部胶囊 Toast 提示状态（隐藏窗口时自动清零，防止跨场景残留）。
#[derive(Debug, Clone)]
pub struct ToastState {
    pub message: String,
    pub expire_tick_ms: u64,
}

/// 状态机输出给 `app.rs` 执行的副作用命令。
#[derive(Debug, Clone)]
pub enum UiCommand {
    Redraw,
    QueryReload { reset_scroll: bool },
    LoadMoreIfNeeded,
    ClearSearchInput,
    FocusSearchInput,
    HideWindow,
    PasteItem { id: String, plain_only: bool },
    CopyItemOnly { id: String, plain_only: bool },
    ToggleFavorite(String),
    ExecuteDelete(String),
    OpenPreview(String),
    ClosePreview,
    RunOcr(String),
    OpenNoteEditor { id: String, current_note: String },
    ConfirmNoteEditor,
    CloseNoteEditor,
    RevealItemFile(String),
    OpenUrl(String),
    TogglePinned,
    OpenSettingsWindow,
}

/// 主浮窗全部逻辑 UI 状态。
pub struct UiState {
    pub tab: CategoryTab,
    pub query: String,
    pub items: Vec<ClipItem>,
    pub total_filtered: usize,
    pub counts: GroupCounts,
    pub selected_index: Option<usize>,
    pub hovered: HitZone,
    pub pressed: HitZone,
    pub scroll_y: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub font_scale: f32,
    pub ui_style: UiStyle,
    pub dpi_scale: f32,
    pub hotkey_registered: bool,
    pub search_focused: bool,
    pub search_edit_hovered: bool,
    pub dragging_scrollbar: bool,
    pub scrollbar_drag_offset: f32,
    pub context_menu: Option<ContextMenuState>,
    pub delete_confirm: Option<DeleteConfirmState>,
    pub note_editor: Option<NoteEditorState>,
    pub lightbox: Option<LightboxState>,
    pub toast: Option<ToastState>,
    pub loading_more: bool,
}

impl UiState {
    pub fn new(viewport_w: f32, viewport_h: f32) -> Self {
        Self {
            tab: CategoryTab::All,
            query: String::new(),
            items: Vec::new(),
            total_filtered: 0,
            counts: GroupCounts::default(),
            selected_index: None,
            hovered: HitZone::None,
            pressed: HitZone::None,
            scroll_y: 0.0,
            viewport_w,
            viewport_h,
            font_scale: 1.0,
            ui_style: UiStyle::EcoPaste,
            dpi_scale: 1.0,
            hotkey_registered: true,
            search_focused: false,
            search_edit_hovered: false,
            dragging_scrollbar: false,
            scrollbar_drag_offset: 0.0,
            context_menu: None,
            delete_confirm: None,
            note_editor: None,
            lightbox: None,
            toast: None,
            loading_more: false,
        }
    }

    /// 当前是否有全窗/弹窗遮罩覆盖主列表（用于及时隐藏原生 `search_edit` 防止穿透）。
    pub fn has_blocking_overlay(&self) -> bool {
        self.lightbox.is_some()
            || self.delete_confirm.is_some()
            || self.note_editor.is_some()
            || self.context_menu.is_some()
    }

    pub fn metrics(&self) -> LayoutMetrics {
        LayoutMetrics::compute(
            self.viewport_w,
            self.viewport_h,
            self.font_scale,
            self.ui_style,
        )
    }

    pub fn virtual_list(&self, cfg: &AppConfig) -> VirtualListLayout {
        let m = LayoutMetrics::compute(
            self.viewport_w,
            self.viewport_h,
            cfg.font_scale,
            cfg.ui_style,
        );
        compute_virtual_list(
            &self.items,
            m.list_rect,
            m.scrollbar_track_rect,
            self.scroll_y,
            cfg,
            self.dpi_scale,
        )
    }

    pub fn set_toast(&mut self, msg: String, now_tick_ms: u64) {
        self.toast = Some(ToastState {
            message: msg,
            expire_tick_ms: now_tick_ms.saturating_add(1650),
        });
    }

    pub fn prune_expired_toast(&mut self, now_tick_ms: u64) -> bool {
        if let Some(t) = &self.toast {
            if now_tick_ms >= t.expire_tick_ms {
                self.toast = None;
                return true;
            }
        }
        false
    }

    /// 窗口呼出前清理任何过期浮层/Toast 并应用用户呼出习惯。
    pub fn on_before_show(&mut self, cfg: &AppConfig) -> Vec<UiCommand> {
        self.toast = None;
        self.context_menu = None;
        self.delete_confirm = None;
        self.note_editor = None;
        self.hovered = HitZone::None;
        self.pressed = HitZone::None;
        self.search_edit_hovered = false;
        self.dragging_scrollbar = false;

        let mut cmds = Vec::new();
        if cfg.clear_search_on_show && !self.query.is_empty() {
            self.query.clear();
            cmds.push(UiCommand::ClearSearchInput);
        }
        if cfg.back_top_on_show {
            self.scroll_y = 0.0;
            if !self.items.is_empty() {
                self.selected_index = Some(0);
            }
        }
        cmds
    }

    /// 窗口隐藏时清理所有瞬时浮层与大图引用，确保空闲期零冗余内存。
    pub fn on_hide(&mut self) {
        self.toast = None;
        self.context_menu = None;
        self.delete_confirm = None;
        self.note_editor = None;
        self.lightbox = None;
        self.hovered = HitZone::None;
        self.pressed = HitZone::None;
        self.search_edit_hovered = false;
        self.dragging_scrollbar = false;
    }

    /// 返回当前可见区域（含前后 2 张预读缓冲）内需要解码缩略图的图片条目 `(id, value, width, height)`。
    pub fn visible_image_targets(&self, cfg: &AppConfig) -> Vec<(String, String, i32, i32)> {
        let vlist = self.virtual_list(cfg);
        if vlist.visible_cards.is_empty() {
            return Vec::new();
        }
        let first = vlist.visible_cards[0].index.saturating_sub(2);
        let last =
            (vlist.visible_cards.last().map(|c| c.index).unwrap_or(0) + 3).min(self.items.len());
        let mut out = Vec::new();
        for item in &self.items[first..last] {
            if item.clip_type == ClipType::Image && !item.value.trim().is_empty() {
                out.push((item.id.clone(), item.value.clone(), item.width, item.height));
            }
        }
        out
    }

    fn hit_test(&self, x: f32, y: f32, cfg: &AppConfig) -> HitZone {
        if self.delete_confirm.is_some() || self.note_editor.is_some() {
            let layout = compute_modal_layout(
                self.viewport_w,
                self.viewport_h,
                self.note_editor.is_some(),
                cfg.font_scale,
            );
            if layout.confirm_rect.contains(x, y) {
                return HitZone::ModalConfirm;
            }
            if layout.cancel_rect.contains(x, y) {
                return HitZone::ModalCancel;
            }
            if layout.card_rect.contains(x, y) {
                return HitZone::None;
            }
            return HitZone::ModalBackdrop;
        }

        if let Some(menu) = &self.context_menu {
            let layout = compute_context_menu_layout(
                menu.anchor_x,
                menu.anchor_y,
                &menu.entries,
                self.viewport_w,
                self.viewport_h,
            );
            for (action, rect) in layout.item_rects {
                if rect.contains(x, y) {
                    return HitZone::ContextMenuItem(action);
                }
            }
            if layout.menu_rect.contains(x, y) {
                return HitZone::None;
            }
            return HitZone::ContextMenuBackdrop;
        }

        if let Some(lb) = &self.lightbox {
            let (sy, ch) = lb.text_scroll_metrics();
            let layout = LightboxLayout::compute(
                self.viewport_w,
                self.viewport_h,
                lb.item.clip_type,
                sy,
                ch,
            );
            return layout.hit_test(x, y);
        }

        let m = LayoutMetrics::compute(
            self.viewport_w,
            self.viewport_h,
            cfg.font_scale,
            cfg.ui_style,
        );
        let vlist = compute_virtual_list(
            &self.items,
            m.list_rect,
            m.scrollbar_track_rect,
            self.scroll_y,
            cfg,
            self.dpi_scale,
        );
        hit_test_main(&m, &vlist, !self.query.is_empty(), x, y)
    }

    pub fn cursor_for_hit(&self, hit: HitZone) -> CursorKind {
        match hit {
            HitZone::SearchBox => CursorKind::IBeam,
            HitZone::SearchClear
            | HitZone::Tab(_)
            | HitZone::PinButton
            | HitZone::SettingsButton
            | HitZone::Card(_)
            | HitZone::CardCopy(_)
            | HitZone::CardPreview(_)
            | HitZone::CardFavorite(_)
            | HitZone::CardDelete(_)
            | HitZone::ScrollbarThumb
            | HitZone::ScrollbarTrack
            | HitZone::ContextMenuItem(_)
            | HitZone::ModalConfirm
            | HitZone::ModalCancel
            | HitZone::LightboxAction(_)
            | HitZone::LightboxScrollbarThumb
            | HitZone::LightboxScrollbarTrack => CursorKind::Hand,
            HitZone::LightboxCanvas => {
                if self.lightbox.as_ref().is_some_and(|lb| lb.is_image()) {
                    CursorKind::Hand
                } else {
                    CursorKind::Arrow
                }
            }
            HitZone::None
            | HitZone::ContextMenuBackdrop
            | HitZone::ModalBackdrop
            | HitZone::LightboxBackdrop => CursorKind::Arrow,
        }
    }

    pub fn on_mouse_move(
        &mut self,
        x: f32,
        y: f32,
        cfg: &AppConfig,
    ) -> (bool, CursorKind, Vec<UiCommand>) {
        let mut cmds = Vec::new();
        if self.dragging_scrollbar {
            let m = LayoutMetrics::compute(
                self.viewport_w,
                self.viewport_h,
                cfg.font_scale,
                cfg.ui_style,
            );
            let vlist = compute_virtual_list(
                &self.items,
                m.list_rect,
                m.scrollbar_track_rect,
                self.scroll_y,
                cfg,
                self.dpi_scale,
            );
            if let Some(thumb) = vlist.scrollbar_thumb {
                let travel = (m.scrollbar_track_rect.height() - thumb.height()).max(1.0);
                let new_thumb_top = (y - self.scrollbar_drag_offset)
                    .clamp(m.scrollbar_track_rect.top, m.scrollbar_track_rect.top + travel);
                let ratio = (new_thumb_top - m.scrollbar_track_rect.top) / travel;
                self.scroll_y = (ratio * vlist.max_scroll).clamp(0.0, vlist.max_scroll);
                if self.should_load_more(&vlist) {
                    cmds.push(UiCommand::LoadMoreIfNeeded);
                }
                return (true, CursorKind::Hand, cmds);
            }
        }

        if let Some(lb) = &mut self.lightbox {
            if lb.is_dragging_text_scrollbar() {
                let (sy, ch) = lb.text_scroll_metrics();
                let layout = LightboxLayout::compute(
                    self.viewport_w,
                    self.viewport_h,
                    lb.item.clip_type,
                    sy,
                    ch,
                );
                if let Some(thumb) = layout.scrollbar_thumb {
                    if lb.move_text_scrollbar_drag(
                        y,
                        layout.scrollbar_track,
                        thumb.height(),
                        layout.text_max_scroll,
                    ) {
                        return (true, CursorKind::Hand, cmds);
                    }
                }
            }
            if lb.move_drag(x, y) {
                return (true, CursorKind::Hand, cmds);
            }
        }

        let hit = self.hit_test(x, y, cfg);
        let changed = hit != self.hovered;
        self.hovered = hit;
        (changed, self.cursor_for_hit(hit), cmds)
    }

    pub fn on_mouse_leave(&mut self) -> bool {
        let mut changed = false;
        if self.hovered != HitZone::None {
            self.hovered = HitZone::None;
            changed = true;
        }
        if self.pressed != HitZone::None {
            self.pressed = HitZone::None;
            changed = true;
        }
        changed
    }

    pub fn on_left_down(&mut self, x: f32, y: f32, cfg: &AppConfig) -> Vec<UiCommand> {
        let hit = self.hit_test(x, y, cfg);
        self.hovered = hit;
        self.pressed = match hit {
            HitZone::None
            | HitZone::ContextMenuBackdrop
            | HitZone::ModalBackdrop
            | HitZone::LightboxBackdrop => HitZone::None,
            other => other,
        };

        match hit {
            HitZone::ModalConfirm => {
                if let Some(confirm) = self.delete_confirm.take() {
                    return vec![UiCommand::ExecuteDelete(confirm.item_id), UiCommand::Redraw];
                }
                if self.note_editor.is_some() {
                    return vec![UiCommand::ConfirmNoteEditor];
                }
                vec![UiCommand::Redraw]
            }
            HitZone::ModalCancel | HitZone::ModalBackdrop => {
                if self.delete_confirm.is_some() {
                    self.delete_confirm = None;
                    return vec![UiCommand::Redraw];
                }
                if matches!(hit, HitZone::ModalCancel) && self.note_editor.is_some() {
                    return vec![UiCommand::CloseNoteEditor];
                }
                Vec::new()
            }
            HitZone::ContextMenuBackdrop => {
                self.context_menu = None;
                vec![UiCommand::Redraw]
            }
            HitZone::ContextMenuItem(action) => {
                let Some(menu) = self.context_menu.take() else {
                    return Vec::new();
                };
                self.dispatch_context_action(action, &menu.item_id, menu.item_index, cfg)
            }
            HitZone::LightboxBackdrop => {
                self.lightbox = None;
                vec![UiCommand::ClosePreview, UiCommand::Redraw]
            }
            HitZone::LightboxCanvas => {
                if let Some(lb) = &mut self.lightbox {
                    if lb.is_image() {
                        lb.start_drag(x, y);
                    }
                }
                Vec::new()
            }
            HitZone::LightboxScrollbarThumb => {
                if let Some(lb) = &mut self.lightbox {
                    let (sy, ch) = lb.text_scroll_metrics();
                    let layout = LightboxLayout::compute(
                        self.viewport_w,
                        self.viewport_h,
                        lb.item.clip_type,
                        sy,
                        ch,
                    );
                    if let Some(thumb) = layout.scrollbar_thumb {
                        lb.start_text_scrollbar_drag(y, thumb.top);
                        return vec![UiCommand::Redraw];
                    }
                }
                Vec::new()
            }
            HitZone::LightboxScrollbarTrack => {
                if let Some(lb) = &mut self.lightbox {
                    let (sy, ch) = lb.text_scroll_metrics();
                    let layout = LightboxLayout::compute(
                        self.viewport_w,
                        self.viewport_h,
                        lb.item.clip_type,
                        sy,
                        ch,
                    );
                    if let Some(thumb) = layout.scrollbar_thumb {
                        lb.jump_text_scrollbar(
                            y,
                            layout.scrollbar_track,
                            thumb.height(),
                            layout.text_max_scroll,
                        );
                        return vec![UiCommand::Redraw];
                    }
                }
                Vec::new()
            }
            HitZone::LightboxAction(action) => self.dispatch_lightbox_action(action),
            HitZone::SearchBox => vec![UiCommand::FocusSearchInput],
            HitZone::SearchClear => {
                self.query.clear();
                vec![
                    UiCommand::ClearSearchInput,
                    UiCommand::QueryReload { reset_scroll: true },
                    UiCommand::FocusSearchInput,
                ]
            }
            HitZone::Tab(tab) => {
                if self.tab != tab {
                    self.tab = tab;
                    self.scroll_y = 0.0;
                    self.selected_index = None;
                    vec![UiCommand::QueryReload { reset_scroll: true }]
                } else {
                    Vec::new()
                }
            }
            HitZone::PinButton => vec![UiCommand::TogglePinned],
            HitZone::SettingsButton => {
                self.context_menu = None;
                vec![UiCommand::OpenSettingsWindow, UiCommand::Redraw]
            }
            HitZone::ScrollbarThumb => {
                let vlist = self.virtual_list(cfg);
                if let Some(thumb) = vlist.scrollbar_thumb {
                    self.dragging_scrollbar = true;
                    self.scrollbar_drag_offset = y - thumb.top;
                }
                vec![UiCommand::Redraw]
            }
            HitZone::ScrollbarTrack => {
                let m = self.metrics();
                let vlist = self.virtual_list(cfg);
                if let Some(thumb) = vlist.scrollbar_thumb {
                    let travel = (m.scrollbar_track_rect.height() - thumb.height()).max(1.0);
                    let target_top = (y - thumb.height() * 0.5)
                        .clamp(m.scrollbar_track_rect.top, m.scrollbar_track_rect.top + travel);
                    let ratio = (target_top - m.scrollbar_track_rect.top) / travel;
                    self.scroll_y = (ratio * vlist.max_scroll).clamp(0.0, vlist.max_scroll);
                    let mut cmds = vec![UiCommand::Redraw];
                    if self.should_load_more(&vlist) {
                        cmds.push(UiCommand::LoadMoreIfNeeded);
                    }
                    return cmds;
                }
                Vec::new()
            }
            HitZone::CardCopy(idx) => {
                self.selected_index = Some(idx);
                if let Some(item) = self.items.get(idx) {
                    return vec![
                        UiCommand::CopyItemOnly {
                            id: item.id.clone(),
                            plain_only: false,
                        },
                        UiCommand::Redraw,
                    ];
                }
                Vec::new()
            }
            HitZone::CardPreview(idx) => {
                self.selected_index = Some(idx);
                if let Some(item) = self.items.get(idx) {
                    return vec![UiCommand::OpenPreview(item.id.clone())];
                }
                Vec::new()
            }
            HitZone::CardFavorite(idx) => {
                self.selected_index = Some(idx);
                if let Some(item) = self.items.get(idx) {
                    return vec![UiCommand::ToggleFavorite(item.id.clone())];
                }
                Vec::new()
            }
            HitZone::CardDelete(idx) => {
                self.selected_index = Some(idx);
                self.request_delete_index(idx, cfg)
            }
            HitZone::Card(idx) => {
                self.selected_index = Some(idx);
                match cfg.paste_trigger {
                    PasteTrigger::SingleCopyDoublePaste => {
                        if let Some(item) = self.items.get(idx) {
                            return vec![
                                UiCommand::CopyItemOnly {
                                    id: item.id.clone(),
                                    plain_only: false,
                                },
                                UiCommand::Redraw,
                            ];
                        }
                    }
                    PasteTrigger::SingleClick => {
                        if let Some(item) = self.items.get(idx) {
                            return vec![UiCommand::PasteItem {
                                id: item.id.clone(),
                                plain_only: false,
                            }];
                        }
                    }
                    PasteTrigger::DoubleClick => {}
                }
                vec![UiCommand::Redraw]
            }
            HitZone::None => Vec::new(),
        }
    }

    pub fn on_left_up(&mut self) -> bool {
        let mut changed = false;
        if self.pressed != HitZone::None {
            self.pressed = HitZone::None;
            changed = true;
        }
        if self.dragging_scrollbar {
            self.dragging_scrollbar = false;
            changed = true;
        }
        if let Some(lb) = &mut self.lightbox {
            if lb.end_drag() {
                changed = true;
            }
        }
        changed
    }

    pub fn on_left_double_click(&mut self, x: f32, y: f32, cfg: &AppConfig) -> Vec<UiCommand> {
        if self.has_blocking_overlay() {
            return Vec::new();
        }
        let hit = self.hit_test(x, y, cfg);
        if let HitZone::Card(idx) = hit {
            self.selected_index = Some(idx);
            if matches!(
                cfg.paste_trigger,
                PasteTrigger::SingleCopyDoublePaste | PasteTrigger::DoubleClick
            ) {
                if let Some(item) = self.items.get(idx) {
                    return vec![UiCommand::PasteItem {
                        id: item.id.clone(),
                        plain_only: false,
                    }];
                }
            }
        }
        Vec::new()
    }

    pub fn on_right_up(&mut self, x: f32, y: f32, cfg: &AppConfig) -> Vec<UiCommand> {
        if self.lightbox.is_some()
            || self.delete_confirm.is_some()
            || self.note_editor.is_some()
        {
            return Vec::new();
        }
        self.context_menu = None;
        let hit = self.hit_test(x, y, cfg);
        let idx = match hit {
            HitZone::Card(i)
            | HitZone::CardCopy(i)
            | HitZone::CardPreview(i)
            | HitZone::CardFavorite(i)
            | HitZone::CardDelete(i) => Some(i),
            _ => None,
        };
        if let Some(i) = idx {
            self.selected_index = Some(i);
            if let Some(item) = self.items.get(i) {
                let mut entries: Vec<(ContextMenuAction, &'static str, bool)> =
                    Vec::with_capacity(9);
                entries.push((ContextMenuAction::Copy, "复制", false));
                entries.push((ContextMenuAction::EditNote, "备注", false));
                match item.clip_type {
                    ClipType::Html | ClipType::Rtf => {
                        entries.push((ContextMenuAction::PastePlain, "粘贴为纯文本", false));
                    }
                    ClipType::Image if !item.search.trim().is_empty() => {
                        entries.push((ContextMenuAction::PastePlain, "粘贴 OCR 文本", false));
                    }
                    ClipType::Files => {
                        entries.push((ContextMenuAction::PastePlain, "粘贴为路径", false));
                    }
                    _ => {}
                }
                entries.push((
                    ContextMenuAction::ToggleFavorite,
                    if item.favorite { "取消收藏" } else { "收藏" },
                    false,
                ));
                if item.subtype == "url" {
                    entries.push((ContextMenuAction::OpenInBrowser, "在浏览器访问", false));
                }
                entries.push((
                    ContextMenuAction::Preview,
                    if item.clip_type == ClipType::Image {
                        "预览图片"
                    } else {
                        "预览全文"
                    },
                    false,
                ));
                if item.clip_type == ClipType::Image {
                    entries.push((ContextMenuAction::RunOcr, "OCR 识图", false));
                    entries.push((
                        ContextMenuAction::RevealFile,
                        "在资源管理器中显示",
                        false,
                    ));
                } else if item.clip_type == ClipType::Files || item.subtype == "path" {
                    entries.push((
                        ContextMenuAction::RevealFile,
                        "在资源管理器中显示",
                        false,
                    ));
                }
                entries.push((ContextMenuAction::Delete, "删除", true));

                self.context_menu = Some(ContextMenuState {
                    item_index: i,
                    item_id: item.id.clone(),
                    anchor_x: x,
                    anchor_y: y,
                    entries,
                });
                return vec![UiCommand::Redraw];
            }
        }
        vec![UiCommand::Redraw]
    }

    pub fn on_mouse_wheel(&mut self, delta: i32, cfg: &AppConfig) -> Vec<UiCommand> {
        if self.delete_confirm.is_some() || self.note_editor.is_some() {
            return Vec::new();
        }
        if self.context_menu.is_some() {
            self.context_menu = None;
            return vec![UiCommand::Redraw];
        }
        if let Some(lb) = &mut self.lightbox {
            if lb.is_image() {
                lb.zoom_by_wheel(delta);
            } else {
                let (sy, ch) = lb.text_scroll_metrics();
                let layout = LightboxLayout::compute(
                    self.viewport_w,
                    self.viewport_h,
                    lb.item.clip_type,
                    sy,
                    ch,
                );
                lb.scroll_text(delta, layout.text_rect.height());
            }
            return vec![UiCommand::Redraw];
        }

        let vlist = self.virtual_list(cfg);
        let step = -(delta as f32 / 120.0) * 76.0;
        let next_scroll = (self.scroll_y + step).clamp(0.0, vlist.max_scroll);
        if (next_scroll - self.scroll_y).abs() < 0.01 {
            return Vec::new();
        }
        self.scroll_y = next_scroll;
        let mut cmds = vec![UiCommand::Redraw];
        if self.should_load_more(&vlist) {
            cmds.push(UiCommand::LoadMoreIfNeeded);
        }
        cmds
    }

    /// 键盘快捷键导航（`↑/↓/Enter/Space/Tab/Ctrl+F/Ctrl+D/Esc/Delete`）。
    pub fn on_key_down(
        &mut self,
        vk: u32,
        ctrl: bool,
        shift: bool,
        cfg: &AppConfig,
    ) -> Vec<UiCommand> {
        const VK_TAB: u32 = 0x09;
        const VK_RETURN: u32 = 0x0D;
        const VK_ESCAPE: u32 = 0x1B;
        const VK_SPACE: u32 = 0x20;
        const VK_HOME: u32 = 0x24;
        const VK_UP: u32 = 0x26;
        const VK_DOWN: u32 = 0x28;
        const VK_DELETE: u32 = 0x2E;
        const VK_D: u32 = 0x44;
        const VK_F: u32 = 0x46;

        if ctrl && vk == VK_F {
            if !self.has_blocking_overlay() {
                return vec![UiCommand::FocusSearchInput];
            }
            return Vec::new();
        }
        if ctrl && vk == VK_D {
            if !self.has_blocking_overlay() {
                if let Some(item) = self.selected_index.and_then(|i| self.items.get(i)) {
                    return vec![UiCommand::ToggleFavorite(item.id.clone())];
                }
            }
            return Vec::new();
        }

        if vk == VK_ESCAPE {
            if self.note_editor.is_some() {
                return vec![UiCommand::CloseNoteEditor];
            }
            if self.delete_confirm.is_some() {
                self.delete_confirm = None;
                return vec![UiCommand::Redraw];
            }
            if self.context_menu.is_some() {
                self.context_menu = None;
                return vec![UiCommand::Redraw];
            }
            if self.lightbox.is_some() {
                self.lightbox = None;
                return vec![UiCommand::ClosePreview, UiCommand::Redraw];
            }
            if !self.query.is_empty() {
                self.query.clear();
                return vec![
                    UiCommand::ClearSearchInput,
                    UiCommand::QueryReload { reset_scroll: true },
                ];
            }
            return vec![UiCommand::HideWindow];
        }

        if let Some(confirm) = &self.delete_confirm {
            if vk == VK_RETURN {
                let id = confirm.item_id.clone();
                self.delete_confirm = None;
                return vec![UiCommand::ExecuteDelete(id), UiCommand::Redraw];
            }
            return Vec::new();
        }

        if self.note_editor.is_some() {
            if vk == VK_RETURN {
                return vec![UiCommand::ConfirmNoteEditor];
            }
            return Vec::new();
        }

        if let Some(lb) = &self.lightbox {
            match vk {
                VK_SPACE => {
                    self.lightbox = None;
                    return vec![UiCommand::ClosePreview, UiCommand::Redraw];
                }
                VK_RETURN => {
                    return vec![UiCommand::CopyItemOnly {
                        id: lb.item.id.clone(),
                        plain_only: shift,
                    }];
                }
                _ => return Vec::new(),
            }
        }

        let closed_menu = self.context_menu.take().is_some();

        let mut cmds = match vk {
            VK_TAB => {
                self.tab = self.tab.next();
                self.scroll_y = 0.0;
                self.selected_index = None;
                vec![UiCommand::QueryReload { reset_scroll: true }]
            }
            VK_DOWN => {
                if self.items.is_empty() {
                    Vec::new()
                } else {
                    let next = match self.selected_index {
                        Some(i) => (i + 1).min(self.items.len() - 1),
                        None => 0,
                    };
                    self.selected_index = Some(next);
                    let vlist = self.virtual_list(cfg);
                    self.scroll_y = ensure_index_visible(
                        &vlist.prefix_y,
                        &vlist.heights,
                        next,
                        self.scroll_y,
                        self.metrics().list_rect.height(),
                    );
                    let mut out = vec![UiCommand::Redraw];
                    if self.should_load_more(&vlist) {
                        out.push(UiCommand::LoadMoreIfNeeded);
                    }
                    out
                }
            }
            VK_UP => {
                if self.items.is_empty() {
                    Vec::new()
                } else {
                    let prev = match self.selected_index {
                        Some(i) => i.saturating_sub(1),
                        None => 0,
                    };
                    self.selected_index = Some(prev);
                    let vlist = self.virtual_list(cfg);
                    self.scroll_y = ensure_index_visible(
                        &vlist.prefix_y,
                        &vlist.heights,
                        prev,
                        self.scroll_y,
                        self.metrics().list_rect.height(),
                    );
                    vec![UiCommand::Redraw]
                }
            }
            VK_RETURN => {
                let idx = self.selected_index.unwrap_or(0);
                if let Some(item) = self.items.get(idx) {
                    vec![UiCommand::PasteItem {
                        id: item.id.clone(),
                        plain_only: shift,
                    }]
                } else {
                    Vec::new()
                }
            }
            VK_SPACE => {
                let idx = self.selected_index.unwrap_or(0);
                if let Some(item) = self.items.get(idx) {
                    vec![UiCommand::OpenPreview(item.id.clone())]
                } else {
                    Vec::new()
                }
            }
            VK_HOME => {
                if self.items.is_empty() {
                    Vec::new()
                } else {
                    self.scroll_y = 0.0;
                    self.selected_index = Some(0);
                    vec![UiCommand::Redraw]
                }
            }
            VK_DELETE => {
                if let Some(idx) = self.selected_index {
                    self.request_delete_index(idx, cfg)
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };

        if closed_menu && cmds.is_empty() {
            cmds.push(UiCommand::Redraw);
        }
        cmds
    }

    fn should_load_more(&self, vlist: &VirtualListLayout) -> bool {
        !self.loading_more
            && self.items.len() < self.total_filtered
            && (vlist.max_scroll - self.scroll_y) < 420.0
    }

    fn request_delete_index(&mut self, idx: usize, cfg: &AppConfig) -> Vec<UiCommand> {
        let Some(item) = self.items.get(idx) else {
            return Vec::new();
        };
        if cfg.delete_confirm {
            let preview = if item.clip_type == ClipType::Image {
                format!("图片 ({}×{})", item.width, item.height)
            } else {
                let text = crate::model::card_preview_text(item);
                let single: String = text
                    .replace(['\r', '\n'], " ")
                    .chars()
                    .take(48)
                    .collect();
                if single.is_empty() {
                    "该剪贴板条目".to_string()
                } else {
                    single
                }
            };
            self.delete_confirm = Some(DeleteConfirmState {
                item_id: item.id.clone(),
                preview,
            });
            vec![UiCommand::Redraw]
        } else {
            vec![UiCommand::ExecuteDelete(item.id.clone())]
        }
    }

    fn dispatch_context_action(
        &mut self,
        action: ContextMenuAction,
        item_id: &str,
        item_index: usize,
        cfg: &AppConfig,
    ) -> Vec<UiCommand> {
        match action {
            ContextMenuAction::Copy => vec![
                UiCommand::CopyItemOnly {
                    id: item_id.to_string(),
                    plain_only: false,
                },
                UiCommand::Redraw,
            ],
            ContextMenuAction::PastePlain => vec![
                UiCommand::PasteItem {
                    id: item_id.to_string(),
                    plain_only: true,
                },
                UiCommand::Redraw,
            ],
            ContextMenuAction::Preview => vec![UiCommand::OpenPreview(item_id.to_string())],
            ContextMenuAction::ToggleFavorite => {
                vec![UiCommand::ToggleFavorite(item_id.to_string())]
            }
            ContextMenuAction::EditNote => {
                let current_note = self
                    .items
                    .get(item_index)
                    .map(|it| it.note.clone())
                    .unwrap_or_default();
                vec![UiCommand::OpenNoteEditor {
                    id: item_id.to_string(),
                    current_note,
                }]
            }
            ContextMenuAction::OpenInBrowser => {
                if let Some(item) = self.items.get(item_index) {
                    let url = item.value.trim().to_string();
                    if !url.is_empty() {
                        return vec![UiCommand::OpenUrl(url), UiCommand::Redraw];
                    }
                }
                vec![UiCommand::Redraw]
            }
            ContextMenuAction::RunOcr => vec![UiCommand::RunOcr(item_id.to_string())],
            ContextMenuAction::RevealFile => vec![UiCommand::RevealItemFile(item_id.to_string())],
            ContextMenuAction::Delete => self.request_delete_index(item_index, cfg),
        }
    }

    fn dispatch_lightbox_action(&mut self, action: LightboxAction) -> Vec<UiCommand> {
        match action {
            LightboxAction::Close => {
                self.lightbox = None;
                vec![UiCommand::ClosePreview, UiCommand::Redraw]
            }
            LightboxAction::ZoomFit => {
                if let Some(lb) = &mut self.lightbox {
                    lb.zoom_fit();
                }
                vec![UiCommand::Redraw]
            }
            LightboxAction::ZoomActual => {
                if let Some(lb) = &mut self.lightbox {
                    lb.zoom_actual();
                }
                vec![UiCommand::Redraw]
            }
            LightboxAction::RunOcr => {
                if let Some(lb) = &self.lightbox {
                    return vec![UiCommand::RunOcr(lb.item.id.clone())];
                }
                Vec::new()
            }
            LightboxAction::CopyFull => {
                if let Some(lb) = &self.lightbox {
                    return vec![UiCommand::CopyItemOnly {
                        id: lb.item.id.clone(),
                        plain_only: false,
                    }];
                }
                Vec::new()
            }
            LightboxAction::CopyPlain => {
                if let Some(lb) = &self.lightbox {
                    return vec![UiCommand::CopyItemOnly {
                        id: lb.item.id.clone(),
                        plain_only: true,
                    }];
                }
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(id: &str) -> ClipItem {
        ClipItem {
            id: id.to_string(),
            clip_type: ClipType::Text,
            group: ClipType::Text.default_group(),
            value: "hello".to_string(),
            search: "hello".to_string(),
            count: 5,
            width: 0,
            height: 0,
            favorite: false,
            create_time: "2026-12-20 12:00:00".to_string(),
            note: String::new(),
            subtype: String::new(),
            is_truncated: false,
        }
    }

    #[test]
    fn single_copy_double_paste_and_pressed_state() {
        let mut st = UiState::new(384.0, 650.0);
        st.items.push(sample_item("item-1"));
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.paste_trigger, PasteTrigger::SingleCopyDoublePaste);

        let vlist = st.virtual_list(&cfg);
        let body = vlist.visible_cards[0].body_rect;

        // 默认模式：单击复制、双击粘贴
        let cmds_click = st.on_left_down(body.center_x(), body.center_y(), &cfg);
        assert_eq!(st.pressed, HitZone::Card(0));
        assert!(cmds_click.iter().any(|c| matches!(
            c,
            UiCommand::CopyItemOnly { id, plain_only: false } if id == "item-1"
        )));
        assert!(st.on_left_up());
        assert_eq!(st.pressed, HitZone::None);

        let cmds_dbl = st.on_left_double_click(body.center_x(), body.center_y(), &cfg);
        assert!(cmds_dbl.iter().any(|c| matches!(
            c,
            UiCommand::PasteItem { id, plain_only: false } if id == "item-1"
        )));

        // 单击直接粘贴模式
        cfg.paste_trigger = PasteTrigger::SingleClick;
        let cmds_single = st.on_left_down(body.center_x(), body.center_y(), &cfg);
        assert!(cmds_single.iter().any(|c| matches!(
            c,
            UiCommand::PasteItem { id, plain_only: false } if id == "item-1"
        )));

        // 仅双击粘贴模式：单击仅选中不复制，双击粘贴
        cfg.paste_trigger = PasteTrigger::DoubleClick;
        let cmds_sel = st.on_left_down(body.center_x(), body.center_y(), &cfg);
        assert!(!cmds_sel
            .iter()
            .any(|c| matches!(c, UiCommand::CopyItemOnly { .. } | UiCommand::PasteItem { .. })));
        let cmds_dbl2 = st.on_left_double_click(body.center_x(), body.center_y(), &cfg);
        assert!(cmds_dbl2.iter().any(|c| matches!(
            c,
            UiCommand::PasteItem { id, plain_only: false } if id == "item-1"
        )));
    }
}
