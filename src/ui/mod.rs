//! Direct2D 界面状态机、纯事件路由与命令模型。

pub mod layout;
pub mod lightbox;
pub mod renderer;
pub mod settings_ui;

use crate::{
    config::{AppConfig, PasteTrigger},
    model::{CategoryTab, ClipItem, ClipType, GroupCounts},
};

use self::{
    layout::{
        compute_context_menu_layout, compute_modal_layout, compute_virtual_list,
        ensure_index_visible, hit_test_main, HitZone, LayoutMetrics, VirtualListLayout,
    },
    lightbox::{LightboxAction, LightboxLayout, LightboxState},
    settings_ui::{SettingsAction, SettingsLayout},
};

/// 鼠标光标视觉类型（遵守 `wawlove`：空白区保持普通箭头，可点项统一手型）。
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
    ApplyConfigChanged {
        autostart_changed: Option<bool>,
        theme_changed: bool,
        thumb_height_changed: bool,
        hotkey_changed: bool,
        font_scale_changed: bool,
    },
    OpenDataDir,
    ShowToast(String),
}

/// 主窗口全部逻辑 UI 状态。
pub struct UiState {
    pub tab: CategoryTab,
    pub query: String,
    pub items: Vec<ClipItem>,
    pub total_filtered: usize,
    pub counts: GroupCounts,
    pub selected_index: Option<usize>,
    pub hovered: HitZone,
    pub scroll_y: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub font_scale: f32,
    pub hotkey_registered: bool,
    pub search_focused: bool,
    pub search_edit_hovered: bool,
    pub dragging_scrollbar: bool,
    pub scrollbar_drag_offset: f32,
    pub dragging_settings_scrollbar: bool,
    pub settings_scrollbar_drag_offset: f32,
    pub context_menu: Option<ContextMenuState>,
    pub delete_confirm: Option<DeleteConfirmState>,
    pub note_editor: Option<NoteEditorState>,
    pub lightbox: Option<LightboxState>,
    pub settings_open: bool,
    pub settings_scroll_y: f32,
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
            scroll_y: 0.0,
            viewport_w,
            viewport_h,
            font_scale: 1.0,
            hotkey_registered: true,
            search_focused: false,
            search_edit_hovered: false,
            dragging_scrollbar: false,
            scrollbar_drag_offset: 0.0,
            dragging_settings_scrollbar: false,
            settings_scrollbar_drag_offset: 0.0,
            context_menu: None,
            delete_confirm: None,
            note_editor: None,
            lightbox: None,
            settings_open: false,
            settings_scroll_y: 0.0,
            toast: None,
            loading_more: false,
        }
    }

    /// 当前是否有全窗/弹窗遮罩覆盖主列表（用于及时隐藏原生 `search_edit` 防止穿透）。
    pub fn has_blocking_overlay(&self) -> bool {
        self.lightbox.is_some()
            || self.settings_open
            || self.delete_confirm.is_some()
            || self.note_editor.is_some()
            || self.context_menu.is_some()
    }

    pub fn metrics(&self) -> LayoutMetrics {
        LayoutMetrics::compute(self.viewport_w, self.viewport_h, self.font_scale)
    }

    pub fn virtual_list(&self, cfg: &AppConfig) -> VirtualListLayout {
        let m = LayoutMetrics::compute(self.viewport_w, self.viewport_h, cfg.font_scale);
        compute_virtual_list(
            &self.items,
            m.list_rect,
            m.scrollbar_track_rect,
            self.scroll_y,
            cfg.card_thumb_height,
            cfg.font_scale,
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
        self.search_edit_hovered = false;
        self.dragging_scrollbar = false;
        self.dragging_settings_scrollbar = false;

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
        self.settings_open = false;
        self.hovered = HitZone::None;
        self.search_edit_hovered = false;
        self.dragging_scrollbar = false;
        self.dragging_settings_scrollbar = false;
    }

    /// 返回当前可见区域（含前后 2 张预读缓冲）内需要解码缩略图的图片条目 `(id, value, width, height)`。
    pub fn visible_image_targets(&self, cfg: &AppConfig) -> Vec<(String, String, i32, i32)> {
        let vlist = self.virtual_list(cfg);
        if vlist.visible_cards.is_empty() {
            return Vec::new();
        }
        let first = vlist.visible_cards[0].index.saturating_sub(2);
        let last = (vlist.visible_cards.last().map(|c| c.index).unwrap_or(0) + 3).min(self.items.len());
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

        if self.settings_open {
            let layout = SettingsLayout::compute(
                self.viewport_w,
                self.viewport_h,
                cfg,
                self.settings_scroll_y,
                self.hotkey_registered,
            );
            return layout.hit_test(x, y);
        }

        let m = LayoutMetrics::compute(self.viewport_w, self.viewport_h, cfg.font_scale);
        let vlist = compute_virtual_list(
            &self.items,
            m.list_rect,
            m.scrollbar_track_rect,
            self.scroll_y,
            cfg.card_thumb_height,
            cfg.font_scale,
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
            | HitZone::CardFavorite(_)
            | HitZone::CardDelete(_)
            | HitZone::ScrollbarThumb
            | HitZone::ScrollbarTrack
            | HitZone::ContextMenuItem(_)
            | HitZone::ModalConfirm
            | HitZone::ModalCancel
            | HitZone::LightboxAction(_)
            | HitZone::LightboxScrollbarThumb
            | HitZone::LightboxScrollbarTrack
            | HitZone::SettingsControl(_)
            | HitZone::SettingsScrollbarThumb
            | HitZone::SettingsScrollbarTrack => CursorKind::Hand,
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
            | HitZone::LightboxBackdrop
            | HitZone::SettingsBackdrop => CursorKind::Arrow,
        }
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32, cfg: &AppConfig) -> (bool, CursorKind, Vec<UiCommand>) {
        let mut cmds = Vec::new();
        if self.dragging_scrollbar {
            let m = LayoutMetrics::compute(self.viewport_w, self.viewport_h, cfg.font_scale);
            let vlist = compute_virtual_list(
                &self.items,
                m.list_rect,
                m.scrollbar_track_rect,
                self.scroll_y,
                cfg.card_thumb_height,
                cfg.font_scale,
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

        if self.dragging_settings_scrollbar && self.settings_open {
            let layout = SettingsLayout::compute(
                self.viewport_w,
                self.viewport_h,
                cfg,
                self.settings_scroll_y,
                self.hotkey_registered,
            );
            if let Some(thumb) = layout.scrollbar_thumb {
                if layout.max_scroll > 0.5 {
                    let travel = (layout.scrollbar_track.height() - thumb.height()).max(1.0);
                    let new_top = (y - self.settings_scrollbar_drag_offset)
                        .clamp(layout.scrollbar_track.top, layout.scrollbar_track.top + travel);
                    let ratio = (new_top - layout.scrollbar_track.top) / travel;
                    self.settings_scroll_y = (ratio * layout.max_scroll).clamp(0.0, layout.max_scroll);
                    return (true, CursorKind::Hand, cmds);
                }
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
        if self.hovered != HitZone::None {
            self.hovered = HitZone::None;
            true
        } else {
            false
        }
    }

    pub fn on_left_down(&mut self, x: f32, y: f32, cfg: &mut AppConfig) -> Vec<UiCommand> {
        let hit = self.hit_test(x, y, cfg);
        self.hovered = hit;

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
                // 备注编辑弹窗有草稿防误触，仅“取消”按钮关闭，点击空白不丢稿（遵循 wawlove）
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
            HitZone::SettingsBackdrop => {
                self.settings_open = false;
                self.dragging_settings_scrollbar = false;
                vec![UiCommand::Redraw]
            }
            HitZone::SettingsScrollbarThumb => {
                let layout = SettingsLayout::compute(
                    self.viewport_w,
                    self.viewport_h,
                    cfg,
                    self.settings_scroll_y,
                    self.hotkey_registered,
                );
                if let Some(thumb) = layout.scrollbar_thumb {
                    self.dragging_settings_scrollbar = true;
                    self.settings_scrollbar_drag_offset = y - thumb.top;
                    return vec![UiCommand::Redraw];
                }
                Vec::new()
            }
            HitZone::SettingsScrollbarTrack => {
                let layout = SettingsLayout::compute(
                    self.viewport_w,
                    self.viewport_h,
                    cfg,
                    self.settings_scroll_y,
                    self.hotkey_registered,
                );
                if let Some(thumb) = layout.scrollbar_thumb {
                    if layout.max_scroll > 0.5 {
                        let travel = (layout.scrollbar_track.height() - thumb.height()).max(1.0);
                        let target_top = (y - thumb.height() * 0.5).clamp(
                            layout.scrollbar_track.top,
                            layout.scrollbar_track.top + travel,
                        );
                        let ratio = (target_top - layout.scrollbar_track.top) / travel;
                        self.settings_scroll_y =
                            (ratio * layout.max_scroll).clamp(0.0, layout.max_scroll);
                        return vec![UiCommand::Redraw];
                    }
                }
                Vec::new()
            }
            HitZone::SettingsControl(action) => self.dispatch_settings_action(action, cfg),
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
                self.settings_open = true;
                self.settings_scroll_y = 0.0;
                self.context_menu = None;
                vec![UiCommand::Redraw]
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
                    return vec![UiCommand::CopyItemOnly {
                        id: item.id.clone(),
                        plain_only: false,
                    }];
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
                if cfg.paste_trigger == PasteTrigger::SingleClick {
                    if let Some(item) = self.items.get(idx) {
                        return vec![UiCommand::PasteItem {
                            id: item.id.clone(),
                            plain_only: false,
                        }];
                    }
                }
                vec![UiCommand::Redraw]
            }
            HitZone::None => Vec::new(),
        }
    }

    pub fn on_left_up(&mut self) -> bool {
        let mut changed = false;
        if self.dragging_scrollbar {
            self.dragging_scrollbar = false;
            changed = true;
        }
        if self.dragging_settings_scrollbar {
            self.dragging_settings_scrollbar = false;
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
            if cfg.paste_trigger == PasteTrigger::DoubleClick {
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
            || self.settings_open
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
            | HitZone::CardFavorite(i)
            | HitZone::CardDelete(i) => Some(i),
            _ => None,
        };
        if let Some(i) = idx {
            self.selected_index = Some(i);
            if let Some(item) = self.items.get(i) {
                let mut entries: Vec<(ContextMenuAction, &'static str, bool)> = Vec::with_capacity(9);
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
                    entries.push((ContextMenuAction::RevealFile, "在文件资源管理器中显示", false));
                } else if item.clip_type == ClipType::Files || item.subtype == "path" {
                    entries.push((ContextMenuAction::RevealFile, "在文件资源管理器中显示", false));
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
        if self.settings_open {
            let layout = SettingsLayout::compute(
                self.viewport_w,
                self.viewport_h,
                cfg,
                self.settings_scroll_y,
                self.hotkey_registered,
            );
            if layout.max_scroll > 0.5 {
                let step = -(delta as f32 / 120.0) * 48.0;
                self.settings_scroll_y = (self.settings_scroll_y + step).clamp(0.0, layout.max_scroll);
                return vec![UiCommand::Redraw];
            }
            return Vec::new();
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

    /// 键盘快捷键导航（`↑/↓/Enter/Space/Tab/Ctrl+F/Esc/Delete`）。
    pub fn on_key_down(&mut self, vk: u32, ctrl: bool, shift: bool, cfg: &AppConfig) -> Vec<UiCommand> {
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
            if self.settings_open {
                self.settings_open = false;
                self.dragging_settings_scrollbar = false;
                return vec![UiCommand::Redraw];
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

        if self.settings_open {
            return Vec::new();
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
            ContextMenuAction::ToggleFavorite => vec![UiCommand::ToggleFavorite(item_id.to_string())],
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

    fn dispatch_settings_action(
        &mut self,
        action: SettingsAction,
        cfg: &mut AppConfig,
    ) -> Vec<UiCommand> {
        let mut autostart_changed = None;
        let mut theme_changed = false;
        let mut thumb_height_changed = false;
        let mut hotkey_changed = false;
        let mut font_scale_changed = false;

        match action {
            SettingsAction::CloseHeader | SettingsAction::CloseDone => {
                self.settings_open = false;
                self.dragging_settings_scrollbar = false;
                return vec![UiCommand::Redraw];
            }
            SettingsAction::OpenDataDir => {
                return vec![UiCommand::OpenDataDir];
            }
            SettingsAction::SetTheme(mode) => {
                if cfg.theme != mode {
                    cfg.theme = mode;
                    theme_changed = true;
                }
            }
            SettingsAction::SetThumbHeight(h) => {
                if cfg.card_thumb_height != h {
                    cfg.card_thumb_height = h;
                    thumb_height_changed = true;
                }
            }
            SettingsAction::SetFontScalePct(pct) => {
                let next = ((pct as f32) / 100.0).clamp(0.85, 1.35);
                if (cfg.font_scale - next).abs() > 0.005 {
                    cfg.font_scale = next;
                    self.font_scale = next;
                    font_scale_changed = true;
                }
            }
            SettingsAction::SetHotkey(hk) => {
                if !cfg.hotkey.eq_ignore_ascii_case(hk) || !self.hotkey_registered {
                    cfg.hotkey = hk.to_string();
                    hotkey_changed = true;
                }
            }
            SettingsAction::SetPasteTrigger(trigger) => {
                cfg.paste_trigger = trigger;
            }
            SettingsAction::ToggleAutoFocusSearch => {
                cfg.auto_focus_search = !cfg.auto_focus_search;
            }
            SettingsAction::ToggleClearSearchOnShow => {
                cfg.clear_search_on_show = !cfg.clear_search_on_show;
            }
            SettingsAction::ToggleBackTopOnShow => {
                cfg.back_top_on_show = !cfg.back_top_on_show;
            }
            SettingsAction::ToggleDeleteConfirm => {
                cfg.delete_confirm = !cfg.delete_confirm;
            }
            SettingsAction::ToggleAutoSort => {
                cfg.auto_sort = !cfg.auto_sort;
            }
            SettingsAction::ToggleOcrEnabled => {
                cfg.ocr_enabled = !cfg.ocr_enabled;
            }
            SettingsAction::ToggleAutoStart => {
                cfg.auto_start = !cfg.auto_start;
                autostart_changed = Some(cfg.auto_start);
            }
        }

        cfg.clamp();
        vec![
            UiCommand::ApplyConfigChanged {
                autostart_changed,
                theme_changed,
                thumb_height_changed,
                hotkey_changed,
                font_scale_changed,
            },
            UiCommand::Redraw,
        ]
    }
}
