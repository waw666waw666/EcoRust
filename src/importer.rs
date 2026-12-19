//! EcoPaste 0.5.0 数据目录只读迁移导入器。
//!
//! 对静态或已 checkpoint 的源库使用 `file:...?mode=ro&immutable=1` 绝对零写入只读打开（连 `-shm` 都不创建），
//! 对存在活跃 `-wal` 热写入的源库自动退回 `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`；
//! 支持按最新时间比例抽样导入、原子图片复制（含绝对路径回退）、HTML 清洗回填搜索文本与批量事务入库。

use std::{fs, path::Path};

use rusqlite::{params, Connection, OpenFlags};

use crate::{
    db::{extract_image_filename, truncate_chars_str, HistoryDb},
    model::{detect_subtype, strip_html_to_text, ClipGroup, ClipType, ImportStats, NewClip},
};

/// 补填 `search` 字段时的最大字符上限（与数据库 FTS 索引上限对齐，原 `value` 保持完整）。
const IMPORT_SEARCH_MAX_CHARS: usize = 32768;

/// 单次批导缓冲的字节阈值（32 MB），防止超大 HTML 库一次性全量驻留内存。
const FLUSH_BATCH_BYTES: usize = 32 * 1024 * 1024;

/// 单次批导缓冲的最大条数阈值。
const FLUSH_BATCH_COUNT: usize = 2000;

/// EcoPaste 目录导入选项。
#[derive(Debug, Clone, Copy)]
pub struct ImportOptions {
    /// 导入最新记录的比例，范围 `[0.01, 1.0]`（例如 `0.30` 表示最新 30%，`1.0` 表示全量）。
    pub ratio: f64,
    /// 是否将图片条目对应的原图复制到目标 `images/` 目录（已存在时跳过，保持幂等）。
    pub copy_images: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            ratio: 1.0,
            copy_images: true,
        }
    }
}

/// 从原 EcoPaste 数据目录（含 `EcoPaste.db` 与 `images/`）只读导入最新历史至目标 `HistoryDb`。
pub fn import_ecopaste_dir(
    src_dir: &Path,
    dst_db: &HistoryDb,
    dst_images_dir: &Path,
    opts: &ImportOptions,
) -> Result<ImportStats, String> {
    let src_db_path = src_dir.join("EcoPaste.db");
    if !src_db_path.is_file() {
        return Err(format!("未找到源 EcoPaste.db: {}", src_db_path.display()));
    }

    // 严格只读打开源库：无活跃 WAL 时使用 immutable=1 零写入 URI（绝不创建 -shm），
    // 有活跃非空 WAL 时回退普通只读 + query_only 避免漏读或损坏。
    let src_conn = open_source_readonly(src_dir, &src_db_path)?;

    let total_i64: i64 = src_conn
        .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
        .map_err(|e| format!("读取源库 history 总数失败: {e}"))?;
    let total_source = total_i64.max(0) as usize;

    let mut stats = ImportStats {
        total_source,
        ..ImportStats::default()
    };
    if total_source == 0 {
        return Ok(stats);
    }

    let clamped_ratio = if opts.ratio.is_finite() {
        opts.ratio.clamp(0.01, 1.0)
    } else {
        1.0
    };
    let limit = (((total_source as f64) * clamped_ratio).round().max(1.0) as usize).min(total_source);

    if opts.copy_images {
        fs::create_dir_all(dst_images_dir)
            .map_err(|e| format!("创建目标图片目录 {} 失败: {e}", dst_images_dir.display()))?;
    }
    let src_images_dir = src_dir.join("images");

    let sql = "\
        SELECT \
            coalesce(id, ''), \
            coalesce(type, 'text'), \
            coalesce([group], ''), \
            coalesce(value, ''), \
            coalesce(search, ''), \
            CAST(coalesce(count, 0) AS INTEGER), \
            CAST(coalesce(width, 0) AS INTEGER), \
            CAST(coalesce(height, 0) AS INTEGER), \
            CAST(coalesce(favorite, 0) AS INTEGER), \
            coalesce(createTime, ''), \
            coalesce(note, ''), \
            coalesce(subtype, '') \
        FROM history \
        ORDER BY createTime DESC, rowid DESC \
        LIMIT ?1";

    let mut stmt = src_conn
        .prepare(sql)
        .map_err(|e| format!("编译源库查询失败: {e}"))?;
    let mut rows = stmt
        .query(params![limit as i64])
        .map_err(|e| format!("执行源库查询失败: {e}"))?;

    let mut batch: Vec<NewClip> = Vec::with_capacity(limit.min(512));
    let mut batch_bytes: usize = 0;

    while let Some(row) = rows
        .next()
        .map_err(|e| format!("遍历源库记录失败: {e}"))?
    {
        stats.selected += 1;

        let raw_id: String = row.get(0).map_err(|e| format!("读取 id 失败: {e}"))?;
        let raw_type: String = row.get(1).map_err(|e| format!("读取 type 失败: {e}"))?;
        let raw_group: String = row.get(2).map_err(|e| format!("读取 group 失败: {e}"))?;
        let mut value: String = row.get(3).map_err(|e| format!("读取 value 失败: {e}"))?;
        let mut search: String = row.get(4).map_err(|e| format!("读取 search 失败: {e}"))?;
        let mut count: i64 = row.get(5).map_err(|e| format!("读取 count 失败: {e}"))?;
        let width: i32 = row.get::<_, i64>(6).map_err(|e| format!("读取 width 失败: {e}"))? as i32;
        let height: i32 =
            row.get::<_, i64>(7).map_err(|e| format!("读取 height 失败: {e}"))? as i32;
        let favorite: bool =
            row.get::<_, i64>(8).map_err(|e| format!("读取 favorite 失败: {e}"))? != 0;
        let raw_time: String = row
            .get(9)
            .map_err(|e| format!("读取 createTime 失败: {e}"))?;
        let note: String = row.get(10).map_err(|e| format!("读取 note 失败: {e}"))?;
        let mut subtype: String = row.get(11).map_err(|e| format!("读取 subtype 失败: {e}"))?;

        let clip_type = ClipType::from_db_str(&raw_type);
        let group = if raw_group.trim().is_empty() {
            clip_type.default_group()
        } else {
            ClipGroup::from_db_str(&raw_group)
        };

        match clip_type {
            ClipType::Image => {
                let Some(fname) = extract_image_filename(&value) else {
                    stats.skipped_missing_image += 1;
                    continue;
                };
                let primary_path = src_images_dir.join(&fname);
                let (src_img_path, meta) = match fs::metadata(&primary_path) {
                    Ok(m) if m.is_file() => (primary_path, m),
                    _ => {
                        let fallback = Path::new(value.trim());
                        if fallback.is_absolute() {
                            match fs::metadata(fallback) {
                                Ok(m) if m.is_file() => (fallback.to_path_buf(), m),
                                _ => {
                                    stats.skipped_missing_image += 1;
                                    continue;
                                }
                            }
                        } else {
                            stats.skipped_missing_image += 1;
                            continue;
                        }
                    }
                };
                if count <= 0 {
                    count = meta.len() as i64;
                }
                if opts.copy_images {
                    let dst_img_path = dst_images_dir.join(&fname);
                    if !dst_img_path.exists() {
                        let copied = atomic_copy_file(&src_img_path, &dst_img_path, &fname)?;
                        stats.images_copied += 1;
                        stats.image_bytes += copied;
                    }
                }
                value = fname;
            }
            ClipType::Html => {
                if search.trim().is_empty() {
                    let cleaned = strip_html_to_text(&value);
                    search = truncate_chars_str(&cleaned, IMPORT_SEARCH_MAX_CHARS).to_string();
                }
            }
            ClipType::Text => {
                if search.trim().is_empty() {
                    search = truncate_chars_str(&value, IMPORT_SEARCH_MAX_CHARS).to_string();
                }
                if subtype.trim().is_empty() {
                    subtype = detect_subtype(&value);
                }
            }
            ClipType::Rtf | ClipType::Files => {}
        }

        let approx_bytes = value.len() + search.len() + note.len();
        batch_bytes += approx_bytes;
        batch.push(NewClip {
            id: if raw_id.trim().is_empty() {
                None
            } else {
                Some(raw_id)
            },
            clip_type,
            group,
            value,
            search,
            count,
            width,
            height,
            favorite,
            create_time: if raw_time.trim().is_empty() {
                None
            } else {
                Some(raw_time)
            },
            note,
            subtype,
        });

        if batch.len() >= FLUSH_BATCH_COUNT || batch_bytes >= FLUSH_BATCH_BYTES {
            let (imp, dup) = dst_db.bulk_import_rows(&batch)?;
            stats.imported += imp;
            stats.skipped_duplicate += dup;
            batch.clear();
            batch_bytes = 0;
        }
    }

    if !batch.is_empty() {
        let (imp, dup) = dst_db.bulk_import_rows(&batch)?;
        stats.imported += imp;
        stats.skipped_duplicate += dup;
    }

    Ok(stats)
}

/// 构造 SQLite 零写入只读 URI（`file:<percent_encoded_path>?mode=ro&immutable=1`），
/// 正确处理 Windows 盘符、反斜杠、扩展前缀 `\\?\`、`%`/`?`/`#`/空格及中文 UTF-8 路径。
fn build_sqlite_immutable_uri(path: &Path) -> Result<String, String> {
    let raw = path
        .to_str()
        .ok_or_else(|| format!("源数据库路径包含无效 UTF-8 字符: {}", path.display()))?;

    let stripped = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.to_string()
    };

    let slash_path = stripped.replace('\\', "/");

    let mut encoded = String::with_capacity(slash_path.len() + 32);
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in slash_path.as_bytes() {
        match b {
            b'%' => encoded.push_str("%25"),
            b'?' => encoded.push_str("%3F"),
            b'#' => encoded.push_str("%23"),
            b' ' => encoded.push_str("%20"),
            _ if b >= 0x80 => {
                encoded.push('%');
                encoded.push(HEX[(b >> 4) as usize] as char);
                encoded.push(HEX[(b & 0x0F) as usize] as char);
            }
            _ => encoded.push(b as char),
        }
    }

    let bytes = slash_path.as_bytes();
    let is_win_drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'/';

    if is_win_drive {
        Ok(format!("file:///{encoded}?mode=ro&immutable=1"))
    } else if encoded.starts_with('/') {
        Ok(format!("file://{encoded}?mode=ro&immutable=1"))
    } else {
        Ok(format!("file:{encoded}?mode=ro&immutable=1"))
    }
}

/// 根据同目录 `EcoPaste.db-wal` 状态选择最安全的只读打开策略。
fn open_source_readonly(src_dir: &Path, src_db_path: &Path) -> Result<Connection, String> {
    let wal_path = src_dir.join("EcoPaste.db-wal");
    let has_active_wal = fs::metadata(&wal_path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false);

    let conn = if has_active_wal {
        Connection::open_with_flags(
            src_db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("只读打开活跃 WAL 源数据库 {} 失败: {e}", src_db_path.display()))?
    } else {
        let uri = build_sqlite_immutable_uri(src_db_path)?;
        Connection::open_with_flags(
            &uri,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| {
            format!(
                "以零写入只读模式打开源数据库 {} 失败: {e}",
                src_db_path.display()
            )
        })?
    };

    conn.execute_batch("PRAGMA busy_timeout = 3000; PRAGMA query_only = ON;")
        .map_err(|e| format!("配置源库只读参数失败: {e}"))?;
    Ok(conn)
}

/// 原子图片复制：先写同目录隐藏临时文件 `.{fname}.{pid}.tmp`，再 `fs::rename` 落盘，失败自动清理临时文件。
fn atomic_copy_file(src: &Path, dst: &Path, fname: &str) -> Result<u64, String> {
    let tmp_path = dst.with_file_name(format!(".{fname}.{}.tmp", std::process::id()));
    let copied = match fs::copy(src, &tmp_path) {
        Ok(n) => n,
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("复制图片 {fname} 到临时文件失败: {e}"));
        }
    };
    if let Err(e) = fs::rename(&tmp_path, dst) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("原子落盘图片 {fname} 失败: {e}"));
    }
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CategoryTab, ListFilter};

    /// 最小有效 1x1 PNG 字节序列（用于模拟源目录图片文件）。
    const TINY_PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    fn setup_mock_ecopaste_source(src_dir: &Path) {
        let images_dir = src_dir.join("images");
        fs::create_dir_all(&images_dir).unwrap();
        fs::write(images_dir.join("valid_shot.png"), TINY_PNG).unwrap();

        let src_db = src_dir.join("EcoPaste.db");
        let conn = Connection::open(&src_db).unwrap();
        conn.execute_batch(
            "CREATE TABLE history (
                id TEXT PRIMARY KEY,
                type TEXT,
                [group] TEXT,
                value TEXT,
                search TEXT,
                count INTEGER,
                width INTEGER,
                height INTEGER,
                favorite INTEGER DEFAULT 0,
                createTime TEXT,
                note TEXT,
                subtype TEXT
            );
            INSERT INTO history (id, type, [group], value, search, count, width, height, favorite, createTime, note, subtype) VALUES
                ('row_6_img_ok', 'image', 'image', 'D:\\OldEcoPaste\\images\\valid_shot.png', '', 0, 1, 1, 1, '2026-12-19 16:00:00', '有效截图', ''),
                ('row_5_img_miss', 'image', 'image', 'missing_shot.png', '', 0, 100, 100, 0, '2026-12-19 15:00:00', '', ''),
                ('row_4_html', 'html', 'text', '<html><style>p{color:red}</style><body><p>HTML <b>清洗测试</b> &amp; 搜索</p></body></html>', '', 12, 0, 0, 0, '2026-12-19 14:00:00', '', ''),
                ('row_3_url', 'text', 'text', 'https://rust-lang.org/tools', '', 27, 0, 0, 0, '2026-12-19 13:00:00', '', ''),
                ('row_2_text', 'text', 'text', '历史纯文本记录', '历史纯文本记录', 7, 0, 0, 1, '2026-12-19 12:00:00', '旧备注', ''),
                ('row_1_files', 'files', 'files', '[\"D:\\\\Docs\\\\report.pdf\"]', 'report.pdf', 4096, 0, 0, 0, '2026-12-19 11:00:00', '', '');",
        )
        .unwrap();
    }

    #[test]
    fn import_50_percent_idempotent_then_100_percent_and_source_unmodified() {
        let base = std::env::temp_dir().join(format!(
            "ecorust_importer_test_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::remove_dir_all(&base);
        let src_dir = base.join("src_ecopaste");
        let dst_dir = base.join("dst_ecorust");
        let dst_images = dst_dir.join("images");
        setup_mock_ecopaste_source(&src_dir);

        let src_db_path = src_dir.join("EcoPaste.db");
        let src_bytes_before = fs::read(&src_db_path).unwrap();

        let dst_db = HistoryDb::open(&dst_dir.join("EcoPaste.db")).unwrap();

        // 1. 首次 50% 导入（最新 3 条：row_6_img_ok、row_5_img_miss、row_4_html）
        let stats_50 = import_ecopaste_dir(
            &src_dir,
            &dst_db,
            &dst_images,
            &ImportOptions {
                ratio: 0.50,
                copy_images: true,
            },
        )
        .unwrap();
        assert_eq!(stats_50.total_source, 6);
        assert_eq!(stats_50.selected, 3);
        assert_eq!(stats_50.imported, 2);
        assert_eq!(stats_50.skipped_duplicate, 0);
        assert_eq!(stats_50.skipped_missing_image, 1);
        assert_eq!(stats_50.images_copied, 1);
        assert_eq!(stats_50.image_bytes, TINY_PNG.len() as u64);
        assert!(dst_images.join("valid_shot.png").is_file());

        // 验证图片条目文件名已归一化且 count 回填为真实文件字节数
        let img_item = dst_db.get_full_item("row_6_img_ok").unwrap().unwrap();
        assert_eq!(img_item.value, "valid_shot.png");
        assert_eq!(img_item.count, TINY_PNG.len() as i64);
        assert!(img_item.favorite);
        assert_eq!(img_item.note, "有效截图");

        // 验证 HTML 空 search 已由 strip_html_to_text 回填且可直接搜索
        let html_item = dst_db.get_full_item("row_4_html").unwrap().unwrap();
        assert!(html_item.search.contains("HTML 清洗测试 & 搜索"));
        assert!(!html_item.search.contains("color:red"));
        let html_hits = dst_db
            .query_list(&ListFilter {
                tab: CategoryTab::Text,
                query: "清洗测试".to_string(),
                limit: 10,
                offset: 0,
            })
            .unwrap();
        assert_eq!(html_hits.len(), 1);
        assert_eq!(html_hits[0].id, "row_4_html");

        // 2. 再次执行 50% 导入：验证完全幂等（0 新增、0 重复复制图片）
        let stats_50_again = import_ecopaste_dir(
            &src_dir,
            &dst_db,
            &dst_images,
            &ImportOptions {
                ratio: 0.50,
                copy_images: true,
            },
        )
        .unwrap();
        assert_eq!(stats_50_again.selected, 3);
        assert_eq!(stats_50_again.imported, 0);
        assert_eq!(stats_50_again.skipped_duplicate, 2);
        assert_eq!(stats_50_again.skipped_missing_image, 1);
        assert_eq!(stats_50_again.images_copied, 0);
        assert_eq!(stats_50_again.image_bytes, 0);

        // 3. 执行 100% 导入：补齐剩余 3 条（row_3_url、row_2_text、row_1_files）
        let stats_100 = import_ecopaste_dir(
            &src_dir,
            &dst_db,
            &dst_images,
            &ImportOptions {
                ratio: 1.0,
                copy_images: true,
            },
        )
        .unwrap();
        assert_eq!(stats_100.total_source, 6);
        assert_eq!(stats_100.selected, 6);
        assert_eq!(stats_100.imported, 3);
        assert_eq!(stats_100.skipped_duplicate, 2);
        assert_eq!(stats_100.skipped_missing_image, 1);
        assert_eq!(stats_100.images_copied, 0);
        assert_eq!(stats_100.image_bytes, 0);

        // 验证空 search 与空 subtype 的 URL 文本已自动回填
        let url_item = dst_db.get_full_item("row_3_url").unwrap().unwrap();
        assert_eq!(url_item.search, "https://rust-lang.org/tools");
        assert_eq!(url_item.subtype, "url");

        // 验证源库严格未被修改且未在源目录生成 WAL/SHM/Journal 文件
        let src_bytes_after = fs::read(&src_db_path).unwrap();
        assert_eq!(src_bytes_before, src_bytes_after);
        assert!(!src_dir.join("EcoPaste.db-wal").exists());
        assert!(!src_dir.join("EcoPaste.db-shm").exists());
        assert!(!src_dir.join("EcoPaste.db-journal").exists());

        let counts = dst_db.group_counts().unwrap();
        assert_eq!(counts.all, 5);
        assert_eq!(counts.text, 3);
        assert_eq!(counts.image, 1);
        assert_eq!(counts.files, 1);
        assert_eq!(counts.favorite, 2);

        drop(dst_db);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sqlite_immutable_uri_encodes_windows_special_chars_and_chinese() {
        let uri = build_sqlite_immutable_uri(Path::new(r"C:\测试 目录\100%#a?b\EcoPaste.db"))
            .unwrap();
        assert_eq!(
            uri,
            "file:///C:/%E6%B5%8B%E8%AF%95%20%E7%9B%AE%E5%BD%95/100%25%23a%3Fb/EcoPaste.db?mode=ro&immutable=1"
        );

        let extended = build_sqlite_immutable_uri(Path::new(r"\\?\D:\Data\EcoPaste.db")).unwrap();
        assert_eq!(extended, "file:///D:/Data/EcoPaste.db?mode=ro&immutable=1");

        let rel = build_sqlite_immutable_uri(Path::new(r"sub\EcoPaste.db")).unwrap();
        assert_eq!(rel, "file:sub/EcoPaste.db?mode=ro&immutable=1");
    }

    #[test]
    fn import_wal_source_with_chinese_path_is_strictly_zero_write() {
        let base = std::env::temp_dir().join(format!(
            "ecorust_wal_中文测试_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::remove_dir_all(&base);
        let src_dir = base.join("源库 中文 WAL #1%");
        let fallback_dir = base.join("外部绝对路径图库");
        let dst_dir = base.join("dst_ecorust");
        let dst_images = dst_dir.join("images");

        fs::create_dir_all(src_dir.join("images")).unwrap();
        fs::create_dir_all(&fallback_dir).unwrap();
        fs::write(src_dir.join("images").join("wal_shot.png"), TINY_PNG).unwrap();
        let fallback_img = fallback_dir.join("external_abs.png");
        fs::write(&fallback_img, TINY_PNG).unwrap();

        let src_db_path = src_dir.join("EcoPaste.db");
        {
            let conn = Connection::open(&src_db_path).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE history (
                     id TEXT PRIMARY KEY,
                     type TEXT,
                     [group] TEXT,
                     value TEXT,
                     search TEXT,
                     count INTEGER,
                     width INTEGER,
                     height INTEGER,
                     favorite INTEGER DEFAULT 0,
                     createTime TEXT,
                     note TEXT,
                     subtype TEXT
                 );",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO history (id, type, [group], value, search, count, width, height, favorite, createTime, note, subtype) \
                 VALUES (?1, 'text', 'text', 'WAL 中文源库记录', 'WAL 中文源库记录', 10, 0, 0, 1, '2026-12-19 18:00:00', '', '')",
                params!["wal_row_1"],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO history (id, type, [group], value, search, count, width, height, favorite, createTime, note, subtype) \
                 VALUES (?1, 'image', 'image', 'wal_shot.png', '', 0, 1, 1, 0, '2026-12-19 18:01:00', '', '')",
                params!["wal_row_2"],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO history (id, type, [group], value, search, count, width, height, favorite, createTime, note, subtype) \
                 VALUES (?1, 'image', 'image', ?2, '', 0, 1, 1, 0, '2026-12-19 18:02:00', '', '')",
                params!["wal_row_3", fallback_img.to_string_lossy().as_ref()],
            )
            .unwrap();
            conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        }

        let src_bytes_before = fs::read(&src_db_path).unwrap();
        // 验证源 DB 确实处于 SQLite WAL 格式（文件头第 18、19 字节均为 2）
        assert!(src_bytes_before.len() >= 20);
        assert_eq!(src_bytes_before[18], 2);
        assert_eq!(src_bytes_before[19], 2);
        assert!(!src_dir.join("EcoPaste.db-shm").exists());
        assert!(!src_dir.join("EcoPaste.db-wal").exists());

        let dst_db = HistoryDb::open(&dst_dir.join("EcoPaste.db")).unwrap();
        let stats = import_ecopaste_dir(
            &src_dir,
            &dst_db,
            &dst_images,
            &ImportOptions {
                ratio: 1.0,
                copy_images: true,
            },
        )
        .unwrap();

        assert_eq!(stats.total_source, 3);
        assert_eq!(stats.imported, 3);
        assert_eq!(stats.images_copied, 2);
        assert_eq!(stats.skipped_missing_image, 0);
        assert!(dst_images.join("wal_shot.png").is_file());
        assert!(dst_images.join("external_abs.png").is_file());

        // 确认原子落盘未残留任何 .tmp 文件
        for entry in fs::read_dir(&dst_images).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.ends_with(".tmp"), "不应残留临时文件: {name}");
        }

        // 确认绝对路径回退导入后数据库 value 已归一化为纯文件名
        let ext_item = dst_db.get_full_item("wal_row_3").unwrap().unwrap();
        assert_eq!(ext_item.value, "external_abs.png");

        // 严格零写入断言：WAL 源库字节 100% 未变，且未在源目录新建 -shm / -wal
        let src_bytes_after = fs::read(&src_db_path).unwrap();
        assert_eq!(src_bytes_before, src_bytes_after);
        assert!(!src_dir.join("EcoPaste.db-shm").exists());
        assert!(!src_dir.join("EcoPaste.db-wal").exists());

        drop(dst_db);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn import_active_hot_wal_reads_uncheckpointed_rows() {
        let base = std::env::temp_dir().join(format!(
            "ecorust_hot_wal_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::remove_dir_all(&base);
        let src_dir = base.join("src_hot_wal");
        let dst_dir = base.join("dst_ecorust");
        let dst_images = dst_dir.join("images");
        fs::create_dir_all(&src_dir).unwrap();

        let src_db_path = src_dir.join("EcoPaste.db");
        let writer = Connection::open(&src_db_path).unwrap();
        writer
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA wal_autocheckpoint = 0;
                 CREATE TABLE history (
                     id TEXT PRIMARY KEY,
                     type TEXT,
                     [group] TEXT,
                     value TEXT,
                     search TEXT,
                     count INTEGER,
                     width INTEGER,
                     height INTEGER,
                     favorite INTEGER DEFAULT 0,
                     createTime TEXT,
                     note TEXT,
                     subtype TEXT
                 );
                 INSERT INTO history (id, type, [group], value, search, count, width, height, favorite, createTime, note, subtype)
                 VALUES ('hot_1', 'text', 'text', '未刷盘热写入记录', '未刷盘热写入记录', 8, 0, 0, 0, '2026-12-19 19:00:00', '', '');",
            )
            .unwrap();

        let wal_size = fs::metadata(src_dir.join("EcoPaste.db-wal"))
            .map(|m| m.len())
            .unwrap_or(0);
        assert!(wal_size > 0, "活跃 WAL 文件应为非空");

        let dst_db = HistoryDb::open(&dst_dir.join("EcoPaste.db")).unwrap();
        let stats = import_ecopaste_dir(
            &src_dir,
            &dst_db,
            &dst_images,
            &ImportOptions {
                ratio: 1.0,
                copy_images: false,
            },
        )
        .unwrap();
        assert_eq!(stats.total_source, 1);
        assert_eq!(stats.imported, 1);
        let imported = dst_db.get_full_item("hot_1").unwrap().unwrap();
        assert_eq!(imported.value, "未刷盘热写入记录");

        drop(dst_db);
        drop(writer);
        let _ = fs::remove_dir_all(&base);
    }
}
