//! 主题化设置浮层布局与交互控件定义（适配 EcoPaste v0.5.0 `372×636` 默认紧凑窗宽，首屏均衡零滚动条）。

use crate::config::{AppConfig, PasteTrigger, ThemeMode};

use super::layout::{HitZone, RectF, SCROLLBAR_W};

/// 内置可选呼出热键预设（配置写入与系统注册均使用完整按键名）。
pub const HOTKEY_PRESETS: [&str; 4] = ["Alt+V", "Ctrl+Shift+V", "Alt+C", "Ctrl+Alt+V"];
/// 窄窗分段胶囊紧凑展示文案（防止 `372 DIP` 默认窗宽挤爆截断）。
const HOTKEY_SHORT_LABELS: [&str; 4] = ["Alt+V", "C+S+V", "Alt+C", "C+A+V"];

/// 设置页所有可执行动作（全部即时持久化到 `config.toml` 并热生效）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    SetTheme(ThemeMode),
    SetThumbHeight(i32),
    SetFontScalePct(u16),
    SetHotkey(&'static str),
    SetPasteTrigger(PasteTrigger),
    ToggleAutoFocusSearch,
    ToggleClearSearchOnShow,
    ToggleBackTopOnShow,
    ToggleDeleteConfirm,
    ToggleAutoSort,
    ToggleOcrEnabled,
    ToggleAutoStart,
    OpenDataDir,
    CloseHeader,
    CloseDone,
}

/// 分段选项按钮描述。
#[derive(Debug, Clone)]
pub struct SegmentItem {
    pub action: SettingsAction,
    pub label: &'static str,
    pub rect: RectF,
    pub active: bool,
}

/// 单行设置项类型。
#[derive(Debug, Clone)]
pub enum SettingRowKind {
    Segmented {
        track_rect: RectF,
        segments: Vec<SegmentItem>,
    },
    Toggle {
        action: SettingsAction,
        switch_rect: RectF,
        checked: bool,
    },
    PathAction {
        action: SettingsAction,
        button_rect: RectF,
        button_label: &'static str,
    },
    StatusBadge,
}

/// 单行设置项几何与文案。
#[derive(Debug, Clone)]
pub struct SettingRow {
    pub label: &'static str,
    pub badge_danger: Option<&'static str>,
    pub row_rect: RectF,
    pub kind: SettingRowKind,
}

/// 分组区块几何。
#[derive(Debug, Clone)]
pub struct SettingSection {
    pub title: &'static str,
    pub card_rect: RectF,
    pub title_rect: RectF,
    pub rows: Vec<SettingRow>,
}

/// 设置浮层完整几何快照。
#[derive(Debug, Clone)]
pub struct SettingsLayout {
    pub panel_rect: RectF,
    pub header_rect: RectF,
    pub close_x_rect: RectF,
    pub body_viewport: RectF,
    pub footer_rect: RectF,
    pub done_btn_rect: RectF,
    pub sections: Vec<SettingSection>,
    pub content_height: f32,
    pub max_scroll: f32,
    pub scrollbar_track: RectF,
    pub scrollbar_thumb: Option<RectF>,
}

impl SettingsLayout {
    pub fn compute(
        client_w: f32,
        client_h: f32,
        cfg: &AppConfig,
        scroll_y: f32,
        hotkey_registered: bool,
    ) -> Self {
        let pad = 8.0_f32;
        let panel_rect = RectF::new(
            pad,
            pad,
            (client_w - pad).max(pad + 300.0),
            (client_h - pad).max(pad + 320.0),
        );
        let header_h = 38.0_f32;
        let footer_h = 40.0_f32;
        let header_rect = RectF::new(
            panel_rect.left,
            panel_rect.top,
            panel_rect.right,
            panel_rect.top + header_h,
        );
        let close_x_rect = RectF::from_xywh(
            panel_rect.right - 10.0 - 24.0,
            panel_rect.top + (header_h - 24.0) * 0.5,
            24.0,
            24.0,
        );
        let footer_rect = RectF::new(
            panel_rect.left,
            panel_rect.bottom - footer_h,
            panel_rect.right,
            panel_rect.bottom,
        );
        let done_btn_rect = RectF::from_xywh(
            footer_rect.right - 12.0 - 68.0,
            footer_rect.top + (footer_h - 26.0) * 0.5,
            68.0,
            26.0,
        );

        let body_viewport = RectF::new(
            panel_rect.left,
            header_rect.bottom,
            panel_rect.right,
            footer_rect.top,
        );

        // 紧凑均衡排版：总高度 521 DIP <= 542 DIP，在 372×636 默认窗口下首屏饱满零滚动条
        let top_pad = 8.0_f32;
        let bottom_pad = 8.0_f32;
        let sec_gap = 8.0_f32;
        let sec_title_h = 22.0_f32;
        let sec_bottom_pad = 2.0_f32;
        let seg_row_h = 32.0_f32;
        let toggle_row_h = 27.0_f32;
        let path_row_h = 40.0_f32;
        let status_row_h = 28.0_f32;

        let s1_h = sec_title_h + seg_row_h * 3.0 + sec_bottom_pad; // 120
        let s2_h = sec_title_h + seg_row_h * 2.0 + toggle_row_h * 5.0 + sec_bottom_pad; // 223
        let s3_h = sec_title_h + toggle_row_h * 2.0 + path_row_h + status_row_h + sec_bottom_pad; // 146
        let content_height = top_pad + s1_h + sec_gap + s2_h + sec_gap + s3_h + bottom_pad; // 521

        let vp_h = body_viewport.height().max(1.0);
        let max_scroll = (content_height - vp_h).max(0.0);
        let clamped_scroll = scroll_y.clamp(0.0, max_scroll);

        let card_l = panel_rect.left + 8.0;
        let card_r = panel_rect.right - 8.0;
        let inner_l = card_l + 10.0;
        let inner_r = card_r - 10.0;
        let row_w = (inner_r - inner_l).max(200.0);

        let mut y = body_viewport.top + top_pad - clamped_scroll;
        let mut sections = Vec::with_capacity(3);

        // ===== 分组 1：外观与布局 =====
        let s1_rect = RectF::new(card_l, y, card_r, y + s1_h);
        let s1_title = RectF::new(inner_l, y + 3.0, inner_r, y + sec_title_h);
        let mut ry = y + sec_title_h;
        let theme_seg_w = (row_w - 76.0).clamp(174.0, 214.0);
        let img_seg_w = (row_w - 76.0).clamp(186.0, 224.0);
        let scale_seg_w = (row_w - 96.0).clamp(160.0, 200.0);
        let scale_pct = (cfg.font_scale * 100.0).round() as u16;
        let s1_rows = vec![
            make_segmented_row(
                "主题模式",
                None,
                RectF::new(inner_l, ry, inner_r, ry + seg_row_h),
                theme_seg_w,
                &[
                    (
                        SettingsAction::SetTheme(ThemeMode::Auto),
                        "跟随系统",
                        cfg.theme == ThemeMode::Auto,
                        1.45,
                    ),
                    (
                        SettingsAction::SetTheme(ThemeMode::Light),
                        "浅色",
                        cfg.theme == ThemeMode::Light,
                        1.0,
                    ),
                    (
                        SettingsAction::SetTheme(ThemeMode::Dark),
                        "深色",
                        cfg.theme == ThemeMode::Dark,
                        1.0,
                    ),
                ],
            ),
            {
                ry += seg_row_h;
                make_segmented_row(
                    "图片高度",
                    None,
                    RectF::new(inner_l, ry, inner_r, ry + seg_row_h),
                    img_seg_w,
                    &[
                        (
                            SettingsAction::SetThumbHeight(120),
                            "原版 120",
                            cfg.card_thumb_height <= 135,
                            1.0,
                        ),
                        (
                            SettingsAction::SetThumbHeight(150),
                            "适中 150",
                            cfg.card_thumb_height > 135 && cfg.card_thumb_height < 165,
                            1.0,
                        ),
                        (
                            SettingsAction::SetThumbHeight(180),
                            "大图 180",
                            cfg.card_thumb_height >= 165,
                            1.0,
                        ),
                    ],
                )
            },
            {
                ry += seg_row_h;
                make_segmented_row(
                    "字体大小",
                    None,
                    RectF::new(inner_l, ry, inner_r, ry + seg_row_h),
                    scale_seg_w,
                    &[
                        (
                            SettingsAction::SetFontScalePct(90),
                            "90%",
                            scale_pct <= 95,
                            1.0,
                        ),
                        (
                            SettingsAction::SetFontScalePct(100),
                            "100%",
                            scale_pct > 95 && scale_pct < 108,
                            1.0,
                        ),
                        (
                            SettingsAction::SetFontScalePct(115),
                            "115%",
                            scale_pct >= 108,
                            1.0,
                        ),
                    ],
                )
            },
        ];
        sections.push(SettingSection {
            title: "外观与布局",
            card_rect: s1_rect,
            title_rect: s1_title,
            rows: s1_rows,
        });

        // ===== 分组 2：粘贴与交互 =====
        y += s1_h + sec_gap;
        let s2_rect = RectF::new(card_l, y, card_r, y + s2_h);
        let s2_title = RectF::new(inner_l, y + 3.0, inner_r, y + sec_title_h);
        let mut ry = y + sec_title_h;
        let mut s2_rows = Vec::with_capacity(7);

        let hk_seg_w = (row_w - 108.0).clamp(192.0, 240.0);
        let hk_danger = if hotkey_registered {
            None
        } else {
            Some("已被占用")
        };
        s2_rows.push(make_segmented_row(
            "呼出热键",
            hk_danger,
            RectF::new(inner_l, ry, inner_r, ry + seg_row_h),
            hk_seg_w,
            &[
                (
                    SettingsAction::SetHotkey(HOTKEY_PRESETS[0]),
                    HOTKEY_SHORT_LABELS[0],
                    cfg.hotkey.eq_ignore_ascii_case(HOTKEY_PRESETS[0]),
                    1.0,
                ),
                (
                    SettingsAction::SetHotkey(HOTKEY_PRESETS[1]),
                    HOTKEY_SHORT_LABELS[1],
                    cfg.hotkey.eq_ignore_ascii_case(HOTKEY_PRESETS[1]),
                    1.0,
                ),
                (
                    SettingsAction::SetHotkey(HOTKEY_PRESETS[2]),
                    HOTKEY_SHORT_LABELS[2],
                    cfg.hotkey.eq_ignore_ascii_case(HOTKEY_PRESETS[2]),
                    1.0,
                ),
                (
                    SettingsAction::SetHotkey(HOTKEY_PRESETS[3]),
                    HOTKEY_SHORT_LABELS[3],
                    cfg.hotkey.eq_ignore_ascii_case(HOTKEY_PRESETS[3]),
                    1.0,
                ),
            ],
        ));
        ry += seg_row_h;

        let paste_seg_w = (row_w - 96.0).clamp(150.0, 184.0);
        s2_rows.push(make_segmented_row(
            "粘贴方式",
            None,
            RectF::new(inner_l, ry, inner_r, ry + seg_row_h),
            paste_seg_w,
            &[
                (
                    SettingsAction::SetPasteTrigger(PasteTrigger::DoubleClick),
                    "双击粘贴",
                    cfg.paste_trigger == PasteTrigger::DoubleClick,
                    1.0,
                ),
                (
                    SettingsAction::SetPasteTrigger(PasteTrigger::SingleClick),
                    "单击粘贴",
                    cfg.paste_trigger == PasteTrigger::SingleClick,
                    1.0,
                ),
            ],
        ));
        ry += seg_row_h;

        let toggles_s2 = [
            (
                "呼出窗口自动聚焦搜索框",
                SettingsAction::ToggleAutoFocusSearch,
                cfg.auto_focus_search,
            ),
            (
                "呼出窗口清空上次搜索词",
                SettingsAction::ToggleClearSearchOnShow,
                cfg.clear_search_on_show,
            ),
            (
                "呼出窗口自动回到顶部",
                SettingsAction::ToggleBackTopOnShow,
                cfg.back_top_on_show,
            ),
            (
                "删除条目之前弹出确认",
                SettingsAction::ToggleDeleteConfirm,
                cfg.delete_confirm,
            ),
            (
                "复制或粘贴后自动置顶",
                SettingsAction::ToggleAutoSort,
                cfg.auto_sort,
            ),
        ];
        for (label, action, checked) in toggles_s2 {
            s2_rows.push(make_toggle_row(
                label,
                RectF::new(inner_l, ry, inner_r, ry + toggle_row_h),
                action,
                checked,
            ));
            ry += toggle_row_h;
        }
        sections.push(SettingSection {
            title: "粘贴与交互",
            card_rect: s2_rect,
            title_rect: s2_title,
            rows: s2_rows,
        });

        // ===== 分组 3：系统与数据 =====
        y += s2_h + sec_gap;
        let s3_rect = RectF::new(card_l, y, card_r, y + s3_h);
        let s3_title = RectF::new(inner_l, y + 3.0, inner_r, y + sec_title_h);
        let mut ry = y + sec_title_h;
        let mut s3_rows = Vec::with_capacity(4);
        s3_rows.push(make_toggle_row(
            "Windows 原生图片 OCR 识图",
            RectF::new(inner_l, ry, inner_r, ry + toggle_row_h),
            SettingsAction::ToggleOcrEnabled,
            cfg.ocr_enabled,
        ));
        ry += toggle_row_h;
        s3_rows.push(make_toggle_row(
            "开机自动静默启动",
            RectF::new(inner_l, ry, inner_r, ry + toggle_row_h),
            SettingsAction::ToggleAutoStart,
            cfg.auto_start,
        ));
        ry += toggle_row_h;

        let path_row = RectF::new(inner_l, ry, inner_r, ry + path_row_h);
        let open_btn = RectF::from_xywh(
            path_row.right - 84.0,
            path_row.center_y() - 12.0,
            84.0,
            24.0,
        );
        s3_rows.push(SettingRow {
            label: "数据目录",
            badge_danger: None,
            row_rect: path_row,
            kind: SettingRowKind::PathAction {
                action: SettingsAction::OpenDataDir,
                button_rect: open_btn,
                button_label: "打开目录",
            },
        });
        ry += path_row_h;

        let status_row = RectF::new(inner_l, ry, inner_r, ry + status_row_h);
        s3_rows.push(SettingRow {
            label: "EcoPaste 历史兼容",
            badge_danger: None,
            row_rect: status_row,
            kind: SettingRowKind::StatusBadge,
        });

        sections.push(SettingSection {
            title: "系统与数据",
            card_rect: s3_rect,
            title_rect: s3_title,
            rows: s3_rows,
        });

        let scrollbar_track = RectF::new(
            panel_rect.right - 7.5,
            body_viewport.top + 6.0,
            panel_rect.right - 7.5 + SCROLLBAR_W,
            body_viewport.bottom - 6.0,
        );
        let scrollbar_thumb = if max_scroll > 0.5 {
            let track_h = scrollbar_track.height().max(24.0);
            let thumb_h = ((vp_h / content_height) * track_h).clamp(28.0, track_h);
            let travel = (track_h - thumb_h).max(0.0);
            let ty = scrollbar_track.top + travel * (clamped_scroll / max_scroll);
            Some(RectF::new(
                scrollbar_track.left,
                ty,
                scrollbar_track.right,
                ty + thumb_h,
            ))
        } else {
            None
        };

        Self {
            panel_rect,
            header_rect,
            close_x_rect,
            body_viewport,
            footer_rect,
            done_btn_rect,
            sections,
            content_height,
            max_scroll,
            scrollbar_track,
            scrollbar_thumb,
        }
    }

    pub fn hit_test(&self, x: f32, y: f32) -> HitZone {
        if self.close_x_rect.contains(x, y) {
            return HitZone::SettingsControl(SettingsAction::CloseHeader);
        }
        if self.done_btn_rect.contains(x, y) {
            return HitZone::SettingsControl(SettingsAction::CloseDone);
        }
        if let Some(thumb) = self.scrollbar_thumb {
            let thumb_hit = RectF::new(thumb.left - 3.0, thumb.top, thumb.right + 3.0, thumb.bottom);
            if thumb_hit.contains(x, y) {
                return HitZone::SettingsScrollbarThumb;
            }
            let track_hit = RectF::new(
                self.scrollbar_track.left - 3.0,
                self.scrollbar_track.top,
                self.scrollbar_track.right + 3.0,
                self.scrollbar_track.bottom,
            );
            if track_hit.contains(x, y) {
                return HitZone::SettingsScrollbarTrack;
            }
        }
        if self.body_viewport.contains(x, y) {
            for sec in &self.sections {
                for row in &sec.rows {
                    match &row.kind {
                        SettingRowKind::Segmented { segments, .. } => {
                            for seg in segments {
                                if seg.rect.contains(x, y) {
                                    return HitZone::SettingsControl(seg.action);
                                }
                            }
                        }
                        SettingRowKind::Toggle {
                            action,
                            switch_rect,
                            ..
                        } => {
                            if switch_rect.contains(x, y) || row.row_rect.contains(x, y) {
                                return HitZone::SettingsControl(*action);
                            }
                        }
                        SettingRowKind::PathAction {
                            action,
                            button_rect,
                            ..
                        } => {
                            if button_rect.contains(x, y) {
                                return HitZone::SettingsControl(*action);
                            }
                        }
                        SettingRowKind::StatusBadge => {}
                    }
                }
            }
        }
        if self.panel_rect.contains(x, y) {
            HitZone::None
        } else {
            HitZone::SettingsBackdrop
        }
    }
}

fn make_segmented_row(
    label: &'static str,
    badge_danger: Option<&'static str>,
    row_rect: RectF,
    seg_total_w: f32,
    options: &[(SettingsAction, &'static str, bool, f32)],
) -> SettingRow {
    let clamped_w = seg_total_w.min((row_rect.width() - 60.0).max(120.0));
    let track_h = 24.0_f32;
    let track_rect = RectF::from_xywh(
        row_rect.right - clamped_w,
        row_rect.center_y() - track_h * 0.5,
        clamped_w,
        track_h,
    );
    let inner = track_rect.inset(2.0, 2.0);
    let total_weight: f32 = options
        .iter()
        .map(|(_, _, _, w)| (*w).max(0.01))
        .sum::<f32>()
        .max(0.01);
    let mut segments = Vec::with_capacity(options.len());
    let mut cursor_x = inner.left;
    for (i, &(action, opt_label, active, weight)) in options.iter().enumerate() {
        let seg_w = if i + 1 == options.len() {
            (inner.right - cursor_x).max(1.0)
        } else {
            inner.width() * (weight.max(0.01) / total_weight)
        };
        let r = RectF::from_xywh(cursor_x, inner.top, seg_w, inner.height());
        cursor_x += seg_w;
        segments.push(SegmentItem {
            action,
            label: opt_label,
            rect: r,
            active,
        });
    }
    SettingRow {
        label,
        badge_danger,
        row_rect,
        kind: SettingRowKind::Segmented {
            track_rect,
            segments,
        },
    }
}

fn make_toggle_row(
    label: &'static str,
    row_rect: RectF,
    action: SettingsAction,
    checked: bool,
) -> SettingRow {
    let sw = 36.0_f32;
    let sh = 18.0_f32;
    let switch_rect = RectF::from_xywh(
        row_rect.right - sw,
        row_rect.center_y() - sh * 0.5,
        sw,
        sh,
    );
    SettingRow {
        label,
        badge_danger: None,
        row_rect,
        kind: SettingRowKind::Toggle {
            action,
            switch_rect,
            checked,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_fits_without_scrollbar_on_ecopaste_default_372x636() {
        let cfg = AppConfig::default();
        let layout = SettingsLayout::compute(372.0, 636.0, &cfg, 0.0, true);
        assert!(
            layout.content_height <= layout.body_viewport.height(),
            "content_height={} > viewport={}",
            layout.content_height,
            layout.body_viewport.height()
        );
        assert!(layout.scrollbar_thumb.is_none());
        assert_eq!(
            layout.hit_test(layout.close_x_rect.center_x(), layout.close_x_rect.center_y()),
            HitZone::SettingsControl(SettingsAction::CloseHeader)
        );
        assert_eq!(
            layout.hit_test(layout.done_btn_rect.center_x(), layout.done_btn_rect.center_y()),
            HitZone::SettingsControl(SettingsAction::CloseDone)
        );

        // 校验 120/150/180 三档分段与主题文案对齐
        if let SettingRowKind::Segmented { segments, .. } = &layout.sections[0].rows[0].kind {
            assert_eq!(segments.len(), 3);
            assert_eq!(segments[0].label, "跟随系统");
            assert_eq!(segments[1].label, "浅色");
            assert_eq!(segments[2].label, "深色");
        } else {
            panic!("theme row should be segmented");
        }
        if let SettingRowKind::Segmented { segments, .. } = &layout.sections[0].rows[1].kind {
            assert_eq!(segments.len(), 3);
            assert_eq!(segments[0].label, "原版 120");
            assert_eq!(segments[1].label, "适中 150");
            assert_eq!(segments[2].label, "大图 180");
            assert!(segments[0].active);
        } else {
            panic!("thumb height row should be segmented");
        }
    }

    #[test]
    fn settings_scrollbar_and_hotkey_conflict_badge() {
        let cfg = AppConfig::default();
        let layout = SettingsLayout::compute(360.0, 460.0, &cfg, 0.0, false);
        let thumb = layout.scrollbar_thumb.expect("short window should show scrollbar");
        assert_eq!(
            layout.hit_test(thumb.center_x(), thumb.center_y()),
            HitZone::SettingsScrollbarThumb
        );
        assert_eq!(layout.sections[1].rows[0].badge_danger, Some("已被占用"));

        // 360 DIP 最小窗宽下所有分段按钮不得越界
        for sec in &layout.sections {
            for row in &sec.rows {
                if let SettingRowKind::Segmented {
                    track_rect,
                    segments,
                } = &row.kind
                {
                    assert!(track_rect.left >= row.row_rect.left + 50.0);
                    assert!(track_rect.right <= row.row_rect.right + 0.1);
                    for seg in segments {
                        assert!(seg.rect.width() >= 36.0);
                    }
                }
            }
        }
    }
}
