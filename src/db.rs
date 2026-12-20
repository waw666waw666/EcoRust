//! SQLite 存储引擎：100% 兼容 EcoPaste 0.5.0 `EcoPaste.db` 的 `history` 表结构，
//! 并提供独立轻量 FTS5 全文索引、防大字段内存膨胀的列表截断查询与安全中文/符号检索。

use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use rusqlite::{
    params, params_from_iter, types::Value, Connection, OpenFlags, OptionalExtension, Row,
    Transaction,
};

use crate::model::{
    now_local_parts, now_local_string, stable_hash64, CategoryTab, ClipGroup, ClipItem, ClipType,
    GroupCounts, ListFilter, NewClip,
};

/// FTS5 索引单条 `search_text` 上限（字符数），兼顾检索完整度与索引体积。
const FTS_SEARCH_MAX_CHARS: usize = 32768;

/// `LIKE` 降级查询中拆分空白词项的上限，避免恶意超长查询构造过多条件。
const LIKE_MAX_TERMS: usize = 8;

/// 列表查询统一列投影（对非图片/文件条目在 SQLite 侧直接截断至 2048 字符）。
const LIST_SELECT_COLUMNS: &str = "\
    coalesce(h.id, ''), \
    coalesce(h.type, 'text'), \
    coalesce(h.[group], ''), \
    CASE WHEN coalesce(h.type, 'text') IN ('image', 'files') THEN coalesce(h.value, '') ELSE substr(coalesce(h.value, ''), 1, 2048) END, \
    substr(coalesce(h.search, ''), 1, 2048), \
    CAST(coalesce(h.count, 0) AS INTEGER), \
    CAST(coalesce(h.width, 0) AS INTEGER), \
    CAST(coalesce(h.height, 0) AS INTEGER), \
    CAST(coalesce(h.favorite, 0) AS INTEGER), \
    coalesce(h.createTime, ''), \
    coalesce(h.note, ''), \
    coalesce(h.subtype, ''), \
    CASE WHEN coalesce(h.type, 'text') NOT IN ('image', 'files') AND length(coalesce(h.value, '')) > 2048 THEN 1 ELSE 0 END";

const SCHEMA_SQL: &str = "\
CREATE TABLE IF NOT EXISTS history (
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
CREATE INDEX IF NOT EXISTS idx_history_create_time ON history(createTime DESC);
CREATE INDEX IF NOT EXISTS idx_history_group_time ON history([group], createTime DESC);
CREATE INDEX IF NOT EXISTS idx_history_fav_time ON history(favorite, createTime DESC);
CREATE TABLE IF NOT EXISTS history_dedup (
    item_id TEXT PRIMARY KEY,
    type TEXT NOT NULL,
    value_hash INTEGER NOT NULL,
    value_len INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_history_dedup_lookup ON history_dedup(type, value_hash, value_len);
CREATE VIRTUAL TABLE IF NOT EXISTS history_fts USING fts5(
    item_id UNINDEXED,
    search_text,
    note_text,
    tokenize='trigram case_sensitive 0'
);
";

const PRAGMA_SQL: &str = "\
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA cache_size = -8000;
PRAGMA temp_store = MEMORY;
PRAGMA busy_timeout = 3000;
";

/// 线程安全的剪贴板历史数据库封装（基于内部 `Mutex<Connection>` 支持跨线程共享）。
pub struct HistoryDb {
    conn: Mutex<Connection>,
}

enum SearchPlan {
    None,
    Fts(String),
    Like(Vec<String>),
}

impl HistoryDb {
    /// 打开或创建磁盘上的 `EcoPaste.db`，配置 WAL 与内存上限并确保 FTS5 索引同步。
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("创建数据库目录 {} 失败: {e}", parent.display()))?;
            }
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags)
            .map_err(|e| format!("打开数据库 {} 失败: {e}", path.display()))?;
        Self::from_connection(conn)
    }

    /// 创建纯内存数据库（用于单元测试与无持久化场景）。
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| format!("创建内存数据库失败: {e}"))?;
        Self::from_connection(conn)
    }

    fn from_connection(conn: Connection) -> Result<Self, String> {
        conn.execute_batch(PRAGMA_SQL)
            .map_err(|e| format!("配置 SQLite PRAGMA 失败: {e}"))?;
        conn.execute_batch(SCHEMA_SQL)
            .map_err(|e| format!("初始化数据库表与索引失败: {e}"))?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.ensure_fts_synced()?;
        Ok(db)
    }

    fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>, String> {
        self.conn
            .lock()
            .map_err(|e| format!("获取数据库连接锁失败: {e}"))
    }

    /// 写入或去重置顶一条剪贴板记录。
    ///
    /// - 当 `auto_sort == true` 且已存在相同 `(type, value)` 时，仅刷新该条目的 `createTime`，
    ///   返回 `Ok((existing_id, true))`。
    /// - 否则生成 21 字符随机 ID（若 `clip.id` 为 `None`），在单事务内写入 `history` 与 `history_fts`，
    ///   返回 `Ok((id, false))`。
    pub fn upsert_clip(&self, clip: &NewClip, auto_sort: bool) -> Result<(String, bool), String> {
        let mut conn = self.lock_conn()?;
        let create_time = clip
            .create_time
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(now_local_string);
        let type_str = clip.clip_type.as_db_str();
        let group_str = clip.group.as_db_str();

        let tx = conn
            .transaction()
            .map_err(|e| format!("开启写入事务失败: {e}"))?;

        let value_hash = stable_hash64(clip.value.as_bytes());
        let value_len = clip.value.len() as i64;

        if auto_sort && !clip.value.is_empty() {
            let existing_id: Option<String> = tx
                .query_row(
                    "SELECT h.id \
                     FROM history_dedup d \
                     INNER JOIN history h ON h.id = d.item_id \
                     WHERE d.type = ?1 AND d.value_hash = ?2 AND d.value_len = ?3 AND h.value = ?4 \
                     ORDER BY h.createTime DESC, h.rowid DESC \
                     LIMIT 1",
                    params![type_str, value_hash, value_len, &clip.value],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| format!("去重查询失败: {e}"))?;

            if let Some(existing) = existing_id {
                tx.execute(
                    "UPDATE history SET createTime = ?1 WHERE id = ?2",
                    params![&create_time, &existing],
                )
                .map_err(|e| format!("更新去重条目时间失败: {e}"))?;
                tx.commit()
                    .map_err(|e| format!("提交去重更新事务失败: {e}"))?;
                return Ok((existing, true));
            }
        }

        let id = clip
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(generate_clip_id);

        let fav_int: i32 = if clip.favorite { 1 } else { 0 };

        tx.execute(
            "INSERT INTO history (id, type, [group], value, search, count, width, height, favorite, createTime, note, subtype) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                &id,
                type_str,
                group_str,
                &clip.value,
                &clip.search,
                clip.count,
                clip.width,
                clip.height,
                fav_int,
                &create_time,
                &clip.note,
                &clip.subtype
            ],
        )
        .map_err(|e| format!("插入 history 条目失败: {e}"))?;

        let rowid = tx.last_insert_rowid();
        let fts_search = compute_fts_search(clip.clip_type, &clip.value, &clip.search);
        insert_fts_row(&tx, rowid, &id, fts_search, &clip.note)?;
        tx.execute(
            "INSERT OR REPLACE INTO history_dedup (item_id, type, value_hash, value_len) \
             VALUES (?1, ?2, ?3, ?4)",
            params![&id, type_str, value_hash, value_len],
        )
        .map_err(|e| format!("写入去重索引失败: {e}"))?;

        tx.commit().map_err(|e| format!("提交插入事务失败: {e}"))?;
        Ok((id, false))
    }

    /// 分页查询列表视图条目（文本/HTML/RTF 自动截断至 2048 字符，避免大字段驻留内存）。
    pub fn query_list(&self, filter: &ListFilter) -> Result<Vec<ClipItem>, String> {
        let conn = self.lock_conn()?;
        let plan = build_search_plan(&filter.query);
        let tab_pred = tab_sql_predicate(filter.tab);

        let mut sql = String::with_capacity(512);
        let mut bind_values: Vec<Value> = Vec::new();
        let mut append_tail_limit = true;

        match plan {
            SearchPlan::None => {
                if filter.offset > 0 {
                    // 深分页使用覆盖索引延迟回表，避免扫描被 OFFSET 跳过的完整大字段页
                    sql.push_str("SELECT ");
                    sql.push_str(LIST_SELECT_COLUMNS);
                    sql.push_str(" FROM history h INNER JOIN (SELECT rowid AS rid FROM history h");
                    if let Some(pred) = tab_pred {
                        sql.push_str(" WHERE ");
                        sql.push_str(pred);
                    }
                    sql.push_str(" ORDER BY h.createTime DESC, h.rowid DESC LIMIT ?1 OFFSET ?2) sub ON h.rowid = sub.rid ORDER BY h.createTime DESC, h.rowid DESC");
                    bind_values.push(Value::Integer(filter.limit as i64));
                    bind_values.push(Value::Integer(filter.offset as i64));
                    append_tail_limit = false;
                } else {
                    sql.push_str("SELECT ");
                    sql.push_str(LIST_SELECT_COLUMNS);
                    sql.push_str(" FROM history h");
                    if let Some(pred) = tab_pred {
                        sql.push_str(" WHERE ");
                        sql.push_str(pred);
                    }
                }
            }
            SearchPlan::Fts(fts_expr) => {
                // 直接通过整数 rowid 连接（ensure_fts_synced 保证 1:1 严格对齐），免读 FTS 内容页与 TEXT 二级索引
                sql.push_str("SELECT ");
                sql.push_str(LIST_SELECT_COLUMNS);
                sql.push_str(" FROM history_fts INNER JOIN history h ON h.rowid = history_fts.rowid WHERE history_fts MATCH ?1");
                bind_values.push(Value::Text(fts_expr));
                if let Some(pred) = tab_pred {
                    sql.push_str(" AND ");
                    sql.push_str(pred);
                }
            }
            SearchPlan::Like(patterns) => {
                // 1–2 字符短查询按 createTime DESC 覆盖索引顺序扫描 history 并早停，免全表扫描排序
                sql.push_str("SELECT ");
                sql.push_str(LIST_SELECT_COLUMNS);
                sql.push_str(" FROM history h WHERE ");
                if let Some(pred) = tab_pred {
                    sql.push_str(pred);
                    sql.push_str(" AND ");
                }
                append_history_like_clauses(&mut sql, &patterns, &mut bind_values);
            }
        }

        if append_tail_limit {
            let limit_idx = bind_values.len() + 1;
            let offset_idx = bind_values.len() + 2;
            sql.push_str(&format!(
                " ORDER BY h.createTime DESC, h.rowid DESC LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
            ));
            bind_values.push(Value::Integer(filter.limit as i64));
            bind_values.push(Value::Integer(filter.offset as i64));
        }

        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("编译列表查询失败: {e}"))?;
        let rows = stmt
            .query_map(params_from_iter(bind_values.iter()), map_list_row)
            .map_err(|e| format!("执行列表查询失败: {e}"))?;

        let mut items = Vec::with_capacity(filter.limit.min(256));
        for row in rows {
            items.push(row.map_err(|e| format!("读取列表行失败: {e}"))?);
        }
        Ok(items)
    }

    /// 统计给定分类标签与搜索条件下的总条数（与 `query_list` 语义 100% 一致）。
    pub fn count_filtered(&self, tab: CategoryTab, query: &str) -> Result<usize, String> {
        let conn = self.lock_conn()?;
        let plan = build_search_plan(query);
        let tab_pred = tab_sql_predicate(tab);

        let mut sql = String::with_capacity(256);
        let mut bind_values: Vec<Value> = Vec::new();

        match plan {
            SearchPlan::None => {
                sql.push_str("SELECT COUNT(*) FROM history h");
                if let Some(pred) = tab_pred {
                    sql.push_str(" WHERE ");
                    sql.push_str(pred);
                }
            }
            SearchPlan::Fts(fts_expr) => {
                bind_values.push(Value::Text(fts_expr));
                if let Some(pred) = tab_pred {
                    sql.push_str("SELECT COUNT(*) FROM history_fts INNER JOIN history h ON h.rowid = history_fts.rowid WHERE history_fts MATCH ?1 AND ");
                    sql.push_str(pred);
                } else {
                    sql.push_str("SELECT COUNT(*) FROM history_fts WHERE history_fts MATCH ?1");
                }
            }
            SearchPlan::Like(patterns) => {
                if let Some(pred) = tab_pred {
                    sql.push_str("SELECT COUNT(*) FROM history_fts f INNER JOIN history h ON h.rowid = f.rowid WHERE ");
                    append_like_clauses(&mut sql, &patterns, &mut bind_values);
                    sql.push_str(" AND ");
                    sql.push_str(pred);
                } else {
                    sql.push_str("SELECT COUNT(*) FROM history_fts f WHERE ");
                    append_like_clauses(&mut sql, &patterns, &mut bind_values);
                }
            }
        }

        let count: i64 = conn
            .query_row(&sql, params_from_iter(bind_values.iter()), |row| row.get(0))
            .map_err(|e| format!("统计筛选条目数失败: {e}"))?;
        Ok(count.max(0) as usize)
    }

    /// 利用覆盖索引极速统计 5 个分类标签的实时条数（避免全表扫大字段溢出页）。
    pub fn group_counts(&self) -> Result<GroupCounts, String> {
        let conn = self.lock_conn()?;
        let mut counts = GroupCounts::default();

        {
            let mut stmt = conn
                .prepare("SELECT coalesce([group], 'text'), COUNT(*) FROM history GROUP BY [group]")
                .map_err(|e| format!("编译分组统计查询失败: {e}"))?;
            let mut rows = stmt
                .query([])
                .map_err(|e| format!("执行分组统计查询失败: {e}"))?;
            while let Some(row) = rows
                .next()
                .map_err(|e| format!("读取分组统计行失败: {e}"))?
            {
                let grp: String = row.get(0).map_err(|e| format!("读取分组名失败: {e}"))?;
                let cnt: i64 = row.get(1).map_err(|e| format!("读取分组数量失败: {e}"))?;
                let n = cnt.max(0) as usize;
                counts.all += n;
                match grp.trim().to_ascii_lowercase().as_str() {
                    "text" => counts.text += n,
                    "image" => counts.image += n,
                    "files" => counts.files += n,
                    _ => {}
                }
            }
        }

        let fav: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM history WHERE favorite = 1",
                [],
                |row| row.get(0),
            )
            .map_err(|e| format!("统计收藏数量失败: {e}"))?;
        counts.favorite = fav.max(0) as usize;

        Ok(counts)
    }

    /// 按 ID 获取完整未截断条目（`is_truncated = false`），用于粘贴与详情查看。
    pub fn get_full_item(&self, id: &str) -> Result<Option<ClipItem>, String> {
        let conn = self.lock_conn()?;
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
            WHERE id = ?1 \
            LIMIT 1";

        conn.query_row(sql, params![id], map_full_row)
            .optional()
            .map_err(|e| format!("读取完整条目 {id} 失败: {e}"))
    }

    /// 切换条目的收藏状态，返回切换后的布尔值。
    pub fn toggle_favorite(&self, id: &str) -> Result<bool, String> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("开启收藏切换事务失败: {e}"))?;

        let current: Option<i64> = tx
            .query_row(
                "SELECT CAST(coalesce(favorite, 0) AS INTEGER) FROM history WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("查询收藏状态失败: {e}"))?;

        let Some(cur) = current else {
            return Err(format!("未找到条目: {id}"));
        };
        let next_fav = cur == 0;
        let next_int: i32 = if next_fav { 1 } else { 0 };
        tx.execute(
            "UPDATE history SET favorite = ?1 WHERE id = ?2",
            params![next_int, id],
        )
        .map_err(|e| format!("更新收藏状态失败: {e}"))?;

        tx.commit()
            .map_err(|e| format!("提交收藏切换事务失败: {e}"))?;
        Ok(next_fav)
    }

    /// 更新条目备注并同步更新 `history_fts`。
    pub fn update_note(&self, id: &str, note: &str) -> Result<(), String> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("开启备注更新事务失败: {e}"))?;

        let affected = tx
            .execute(
                "UPDATE history SET note = ?1 WHERE id = ?2",
                params![note, id],
            )
            .map_err(|e| format!("更新条目备注失败: {e}"))?;
        if affected == 0 {
            return Err(format!("未找到条目: {id}"));
        }

        let (rowid, fts_search): (i64, String) = tx
            .query_row(
                "SELECT rowid, \
                    CASE \
                        WHEN coalesce(search, '') != '' THEN substr(search, 1, 32768) \
                        WHEN coalesce(type, 'text') IN ('text', 'files') THEN substr(coalesce(value, ''), 1, 32768) \
                        ELSE '' \
                    END \
                 FROM history WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| format!("读取备注同步索引字段失败: {e}"))?;

        replace_fts_row(&tx, rowid, id, &fts_search, note)?;
        tx.commit()
            .map_err(|e| format!("提交备注更新事务失败: {e}"))?;
        Ok(())
    }

    /// 更新条目的 `search` 纯文本（如图片 OCR 识别回写）并同步更新 `history_fts`。
    pub fn update_search_text(&self, id: &str, search: &str) -> Result<(), String> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("开启搜索文本更新事务失败: {e}"))?;

        let affected = tx
            .execute(
                "UPDATE history SET search = ?1 WHERE id = ?2",
                params![search, id],
            )
            .map_err(|e| format!("更新搜索文本失败: {e}"))?;
        if affected == 0 {
            return Err(format!("未找到条目: {id}"));
        }

        let (rowid, fts_search, note): (i64, String, String) = tx
            .query_row(
                "SELECT rowid, \
                    CASE \
                        WHEN coalesce(search, '') != '' THEN substr(search, 1, 32768) \
                        WHEN coalesce(type, 'text') IN ('text', 'files') THEN substr(coalesce(value, ''), 1, 32768) \
                        ELSE '' \
                    END, \
                    coalesce(note, '') \
                 FROM history WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(|e| format!("读取搜索同步索引字段失败: {e}"))?;

        replace_fts_row(&tx, rowid, id, &fts_search, &note)?;
        tx.commit()
            .map_err(|e| format!("提交搜索文本更新事务失败: {e}"))?;
        Ok(())
    }

    /// 更新条目的创建时间（用于置顶或重排）。
    pub fn touch_create_time(&self, id: &str, new_time: &str) -> Result<(), String> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "UPDATE history SET createTime = ?1 WHERE id = ?2",
                params![new_time, id],
            )
            .map_err(|e| format!("更新创建时间失败: {e}"))?;
        if affected == 0 {
            return Err(format!("未找到条目: {id}"));
        }
        Ok(())
    }

    /// 删除条目并同步清理 `history_fts` 与 `history_dedup`。
    /// 若被删除条目为 `image`，仅当残留历史中对该图片文件名的引用计数归零时，
    /// 返回其图片文件名供调用方安全清理本地原图与缩略图。
    pub fn delete_item(&self, id: &str) -> Result<Option<String>, String> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("开启删除事务失败: {e}"))?;

        let found: Option<(i64, String, String)> = tx
            .query_row(
                "SELECT rowid, coalesce(type, 'text'), coalesce(value, '') FROM history WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|e| format!("查询待删除条目失败: {e}"))?;

        let Some((rowid, raw_type, value)) = found else {
            return Ok(None);
        };

        tx.execute("DELETE FROM history WHERE id = ?1", params![id])
            .map_err(|e| format!("删除 history 条目失败: {e}"))?;

        delete_fts_row(&tx, rowid, id)?;
        tx.execute("DELETE FROM history_dedup WHERE item_id = ?1", params![id])
            .map_err(|e| format!("删除去重索引失败: {e}"))?;

        let orphan_image = if ClipType::from_db_str(&raw_type) == ClipType::Image {
            if let Some(fname) = extract_image_filename(&value) {
                if is_image_referenced_in_tx(&tx, &fname)? {
                    None
                } else {
                    Some(fname)
                }
            } else {
                None
            }
        } else {
            None
        };

        tx.commit().map_err(|e| format!("提交删除事务失败: {e}"))?;
        Ok(orphan_image)
    }

    /// 执行被动 WAL 检查点并回收 SQLite 页缓存内存，平滑收敛 WAL 与常驻内存。
    pub fn checkpoint_passive(&self) {
        if let Ok(conn) = self.lock_conn() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE); PRAGMA shrink_memory;");
        }
    }

    /// 按保留策略清理非收藏条目（`favorite = 0`）：
    /// - 当 `max_count == 0 && retention_days == 0` 时直接返回空列表；
    /// - 同步清理 `history_fts` 与 `history_dedup`；
    /// - 遵循图片引用计数返回可安全物理删除的图片文件名列表。
    pub fn prune_retention(
        &self,
        max_count: usize,
        retention_days: u32,
    ) -> Result<Vec<String>, String> {
        if max_count == 0 && retention_days == 0 {
            return Ok(Vec::new());
        }

        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("开启保留策略清理事务失败: {e}"))?;

        let mut candidate_images: Vec<String> = Vec::new();
        let mut candidate_seen: HashSet<String> = HashSet::new();

        if retention_days > 0 {
            let cutoff = retention_cutoff_string(retention_days);
            let expired: Vec<(i64, String, String, String)> = {
                let mut stmt = tx
                    .prepare(
                        "SELECT rowid, coalesce(id, ''), coalesce(type, 'text'), coalesce(value, '') \
                         FROM history \
                         WHERE coalesce(favorite, 0) = 0 \
                           AND coalesce(createTime, '') != '' \
                           AND createTime < ?1",
                    )
                    .map_err(|e| format!("编译过期条目查询失败: {e}"))?;
                let rows = stmt
                    .query_map(params![&cutoff], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })
                    .map_err(|e| format!("执行过期条目查询失败: {e}"))?;
                let mut list = Vec::new();
                for r in rows {
                    list.push(r.map_err(|e| format!("读取过期条目失败: {e}"))?);
                }
                list
            };
            delete_rows_in_tx(&tx, &expired, &mut candidate_images, &mut candidate_seen)?;
        }

        if max_count > 0 {
            let offset = max_count.min(i64::MAX as usize) as i64;
            let overflow: Vec<(i64, String, String, String)> = {
                let mut stmt = tx
                    .prepare(
                        "SELECT rowid, coalesce(id, ''), coalesce(type, 'text'), coalesce(value, '') \
                         FROM history \
                         WHERE coalesce(favorite, 0) = 0 \
                         ORDER BY createTime DESC, rowid DESC \
                         LIMIT -1 OFFSET ?1",
                    )
                    .map_err(|e| format!("编译超限条目查询失败: {e}"))?;
                let rows = stmt
                    .query_map(params![offset], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })
                    .map_err(|e| format!("执行超限条目查询失败: {e}"))?;
                let mut list = Vec::new();
                for r in rows {
                    list.push(r.map_err(|e| format!("读取超限条目失败: {e}"))?);
                }
                list
            };
            delete_rows_in_tx(&tx, &overflow, &mut candidate_images, &mut candidate_seen)?;
        }

        let mut orphan_images = Vec::new();
        for fname in candidate_images {
            if !is_image_referenced_in_tx(&tx, &fname)? {
                orphan_images.push(fname);
            }
        }

        tx.commit()
            .map_err(|e| format!("提交保留策略清理事务失败: {e}"))?;
        Ok(orphan_images)
    }

    /// 检查并确保 `history_fts`（升级至 `trigram`）与 `history_dedup` 与 `history` 保持同步；
    /// 若已同步则毫秒级返回，若分词器陈旧、缺失或漂移则在单事务内自动重建。
    pub fn ensure_fts_synced(&self) -> Result<(), String> {
        let mut conn = self.lock_conn()?;

        let fts_sql: Option<String> = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'history_fts'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("检查 history_fts 定义失败: {e}"))?;
        let needs_recreate_fts = match fts_sql {
            Some(ref sql) => !sql.to_ascii_lowercase().contains("trigram"),
            None => true,
        };

        let history_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
            .map_err(|e| format!("统计 history 行数失败: {e}"))?;

        if needs_recreate_fts {
            let tx = conn
                .transaction()
                .map_err(|e| format!("开启 FTS trigram 升级事务失败: {e}"))?;
            tx.execute_batch(
                "DROP TABLE IF EXISTS history_fts;\n\
                 CREATE VIRTUAL TABLE history_fts USING fts5(\n\
                     item_id UNINDEXED,\n\
                     search_text,\n\
                     note_text,\n\
                     tokenize='trigram case_sensitive 0'\n\
                 );",
            )
            .map_err(|e| format!("重建 trigram FTS 虚拟表失败: {e}"))?;
            tx.execute(
                "INSERT INTO history_fts (rowid, item_id, search_text, note_text) \
                 SELECT \
                     rowid, \
                     coalesce(id, ''), \
                     CASE \
                         WHEN coalesce(search, '') != '' THEN substr(search, 1, 32768) \
                         WHEN coalesce(type, 'text') IN ('text', 'files') THEN substr(coalesce(value, ''), 1, 32768) \
                         ELSE '' \
                     END, \
                     coalesce(note, '') \
                 FROM history",
                [],
            )
            .map_err(|e| format!("重建 trigram FTS 索引失败: {e}"))?;
            tx.commit()
                .map_err(|e| format!("提交 FTS trigram 升级事务失败: {e}"))?;
        } else {
            let fts_count: i64 = conn
                .query_row("SELECT COUNT(*) FROM history_fts", [], |row| row.get(0))
                .map_err(|e| format!("统计 history_fts 行数失败: {e}"))?;

            let needs_rebuild_fts = if history_count != fts_count {
                true
            } else if history_count == 0 {
                false
            } else {
                let has_mismatch: i64 = conn
                    .query_row(
                        "SELECT EXISTS( \
                            SELECT 1 FROM history h \
                            LEFT JOIN history_fts f ON f.rowid = h.rowid \
                            WHERE f.rowid IS NULL OR f.item_id != coalesce(h.id, '') \
                        )",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(|e| format!("校验 FTS 索引一致性失败: {e}"))?;
                has_mismatch != 0
            };

            if needs_rebuild_fts {
                let tx = conn
                    .transaction()
                    .map_err(|e| format!("开启 FTS 重建事务失败: {e}"))?;
                tx.execute("DELETE FROM history_fts", [])
                    .map_err(|e| format!("清空旧 FTS 索引失败: {e}"))?;
                tx.execute(
                    "INSERT INTO history_fts (rowid, item_id, search_text, note_text) \
                     SELECT \
                         rowid, \
                         coalesce(id, ''), \
                         CASE \
                             WHEN coalesce(search, '') != '' THEN substr(search, 1, 32768) \
                             WHEN coalesce(type, 'text') IN ('text', 'files') THEN substr(coalesce(value, ''), 1, 32768) \
                             ELSE '' \
                         END, \
                         coalesce(note, '') \
                     FROM history",
                    [],
                )
                .map_err(|e| format!("重建 FTS 索引失败: {e}"))?;
                tx.commit()
                    .map_err(|e| format!("提交 FTS 重建事务失败: {e}"))?;
            }
        }

        let dedup_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM history_dedup", [], |row| row.get(0))
            .map_err(|e| format!("统计 history_dedup 行数失败: {e}"))?;

        let needs_rebuild_dedup = if history_count != dedup_count {
            true
        } else if history_count == 0 {
            false
        } else {
            let has_mismatch: i64 = conn
                .query_row(
                    "SELECT EXISTS( \
                        SELECT 1 FROM history h \
                        LEFT JOIN history_dedup d ON d.item_id = coalesce(h.id, '') \
                        WHERE d.item_id IS NULL \
                    )",
                    [],
                    |row| row.get(0),
                )
                .map_err(|e| format!("校验去重索引一致性失败: {e}"))?;
            has_mismatch != 0
        };

        if needs_rebuild_dedup {
            let tx = conn
                .transaction()
                .map_err(|e| format!("开启去重索引重建事务失败: {e}"))?;
            tx.execute("DELETE FROM history_dedup", [])
                .map_err(|e| format!("清空旧去重索引失败: {e}"))?;
            {
                let mut stmt_read = tx
                    .prepare(
                        "SELECT coalesce(id, ''), coalesce(type, 'text'), coalesce(value, '') \
                         FROM history",
                    )
                    .map_err(|e| format!("编译去重索引读取语句失败: {e}"))?;
                let mut stmt_ins = tx
                    .prepare(
                        "INSERT OR REPLACE INTO history_dedup (item_id, type, value_hash, value_len) \
                         VALUES (?1, ?2, ?3, ?4)",
                    )
                    .map_err(|e| format!("编译去重索引写入语句失败: {e}"))?;
                let mut rows = stmt_read
                    .query([])
                    .map_err(|e| format!("扫描 history 重建去重索引失败: {e}"))?;
                while let Some(row) = rows
                    .next()
                    .map_err(|e| format!("读取 history 重建去重索引行失败: {e}"))?
                {
                    let id: String = row.get(0).map_err(|e| format!("读取 id 失败: {e}"))?;
                    let raw_type: String =
                        row.get(1).map_err(|e| format!("读取 type 失败: {e}"))?;
                    let value: String =
                        row.get(2).map_err(|e| format!("读取 value 失败: {e}"))?;
                    let norm_type = ClipType::from_db_str(&raw_type).as_db_str();
                    let hash = stable_hash64(value.as_bytes());
                    let len = value.len() as i64;
                    stmt_ins
                        .execute(params![&id, norm_type, hash, len])
                        .map_err(|e| format!("重建去重索引写入 {id} 失败: {e}"))?;
                }
            }
            tx.commit()
                .map_err(|e| format!("提交去重索引重建事务失败: {e}"))?;
        }

        Ok(())
    }

    /// 单事务高速批量写入（供 `importer` 使用），基于 `history_dedup` 索引 $O(1)$ 查重并跳过已有 `id` 或相同 `(type, value)` 的条目，
    /// 同步维护 `history_fts` 与 `history_dedup`，返回 `(inserted, skipped_dup)`。
    pub fn bulk_import_rows(&self, rows: &[NewClip]) -> Result<(usize, usize), String> {
        if rows.is_empty() {
            return Ok((0, 0));
        }

        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("开启批量导入事务失败: {e}"))?;

        let mut inserted = 0usize;
        let mut skipped = 0usize;

        {
            let mut existing_ids: HashSet<String> = HashSet::with_capacity(rows.len());

            let mut stmt_exists_id = tx
                .prepare("SELECT 1 FROM history WHERE id = ?1 LIMIT 1")
                .map_err(|e| format!("编译 ID 查重语句失败: {e}"))?;
            let mut stmt_exists_val = tx
                .prepare(
                    "SELECT 1 \
                     FROM history_dedup d \
                     INNER JOIN history h ON h.id = d.item_id \
                     WHERE d.type = ?1 AND d.value_hash = ?2 AND d.value_len = ?3 AND h.value = ?4 \
                     LIMIT 1",
                )
                .map_err(|e| format!("编译内容索引查重语句失败: {e}"))?;
            let mut stmt_insert_history = tx
                .prepare(
                    "INSERT INTO history (id, type, [group], value, search, count, width, height, favorite, createTime, note, subtype) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                )
                .map_err(|e| format!("编译批量写入语句失败: {e}"))?;
            let mut stmt_insert_dedup = tx
                .prepare(
                    "INSERT OR REPLACE INTO history_dedup (item_id, type, value_hash, value_len) \
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(|e| format!("编译批量去重索引写入语句失败: {e}"))?;

            for clip in rows {
                let id = match clip.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(existing_like) => {
                        if existing_ids.contains(existing_like) {
                            skipped += 1;
                            continue;
                        }
                        let exists_in_db = stmt_exists_id
                            .query_row(params![existing_like], |_| Ok(()))
                            .optional()
                            .map_err(|e| format!("ID 查重失败: {e}"))?
                            .is_some();
                        if exists_in_db {
                            existing_ids.insert(existing_like.to_string());
                            skipped += 1;
                            continue;
                        }
                        existing_like.to_string()
                    }
                    None => generate_clip_id(),
                };

                let type_str = clip.clip_type.as_db_str();
                let value_hash = stable_hash64(clip.value.as_bytes());
                let value_len = clip.value.len() as i64;

                let is_exact_dup = stmt_exists_val
                    .query_row(
                        params![type_str, value_hash, value_len, &clip.value],
                        |_| Ok(()),
                    )
                    .optional()
                    .map_err(|e| format!("索引内容查重失败: {e}"))?
                    .is_some();
                if is_exact_dup {
                    skipped += 1;
                    continue;
                }

                let create_time = clip
                    .create_time
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(now_local_string);
                let group_str = clip.group.as_db_str();
                let fav_int: i32 = if clip.favorite { 1 } else { 0 };

                stmt_insert_history
                    .execute(params![
                        &id,
                        type_str,
                        group_str,
                        &clip.value,
                        &clip.search,
                        clip.count,
                        clip.width,
                        clip.height,
                        fav_int,
                        &create_time,
                        &clip.note,
                        &clip.subtype
                    ])
                    .map_err(|e| format!("批量插入条目 {id} 失败: {e}"))?;

                let rowid = tx.last_insert_rowid();
                let fts_search = compute_fts_search(clip.clip_type, &clip.value, &clip.search);
                insert_fts_row(&tx, rowid, &id, fts_search, &clip.note)?;

                stmt_insert_dedup
                    .execute(params![&id, type_str, value_hash, value_len])
                    .map_err(|e| format!("批量写入去重索引 {id} 失败: {e}"))?;

                existing_ids.insert(id);
                inserted += 1;
            }
        }

        tx.commit()
            .map_err(|e| format!("提交批量导入事务失败: {e}"))?;
        Ok((inserted, skipped))
    }
}

fn map_list_row(row: &Row<'_>) -> rusqlite::Result<ClipItem> {
    let raw_type: String = row.get(1)?;
    let raw_group: String = row.get(2)?;
    let clip_type = ClipType::from_db_str(&raw_type);
    let group = if raw_group.trim().is_empty() {
        clip_type.default_group()
    } else {
        ClipGroup::from_db_str(&raw_group)
    };
    let fav: i64 = row.get(8)?;
    let is_trunc: i64 = row.get(12)?;
    Ok(ClipItem {
        id: row.get(0)?,
        clip_type,
        group,
        value: row.get(3)?,
        search: row.get(4)?,
        count: row.get(5)?,
        width: row.get::<_, i64>(6)? as i32,
        height: row.get::<_, i64>(7)? as i32,
        favorite: fav != 0,
        create_time: row.get(9)?,
        note: row.get(10)?,
        subtype: row.get(11)?,
        is_truncated: is_trunc != 0,
    })
}

fn map_full_row(row: &Row<'_>) -> rusqlite::Result<ClipItem> {
    let raw_type: String = row.get(1)?;
    let raw_group: String = row.get(2)?;
    let clip_type = ClipType::from_db_str(&raw_type);
    let group = if raw_group.trim().is_empty() {
        clip_type.default_group()
    } else {
        ClipGroup::from_db_str(&raw_group)
    };
    let fav: i64 = row.get(8)?;
    Ok(ClipItem {
        id: row.get(0)?,
        clip_type,
        group,
        value: row.get(3)?,
        search: row.get(4)?,
        count: row.get(5)?,
        width: row.get::<_, i64>(6)? as i32,
        height: row.get::<_, i64>(7)? as i32,
        favorite: fav != 0,
        create_time: row.get(9)?,
        note: row.get(10)?,
        subtype: row.get(11)?,
        is_truncated: false,
    })
}

fn tab_sql_predicate(tab: CategoryTab) -> Option<&'static str> {
    match tab {
        CategoryTab::All => None,
        CategoryTab::Text => Some("h.[group] = 'text'"),
        CategoryTab::Image => Some("h.[group] = 'image'"),
        CategoryTab::Files => Some("h.[group] = 'files'"),
        CategoryTab::Favorite => Some("h.favorite = 1"),
    }
}

fn append_like_clauses(sql: &mut String, patterns: &[String], bind_values: &mut Vec<Value>) {
    for (i, pat) in patterns.iter().enumerate() {
        if i > 0 {
            sql.push_str(" AND ");
        }
        let p = bind_values.len() + 1;
        bind_values.push(Value::Text(pat.clone()));
        sql.push_str(&format!(
            "(f.search_text LIKE ?{p} ESCAPE '\\' OR f.note_text LIKE ?{p} ESCAPE '\\')"
        ));
    }
}

fn append_history_like_clauses(
    sql: &mut String,
    patterns: &[String],
    bind_values: &mut Vec<Value>,
) {
    for (i, pat) in patterns.iter().enumerate() {
        if i > 0 {
            sql.push_str(" AND ");
        }
        let p = bind_values.len() + 1;
        bind_values.push(Value::Text(pat.clone()));
        sql.push_str(&format!(
            "((CASE WHEN coalesce(h.search, '') != '' THEN h.search \
              WHEN coalesce(h.type, 'text') IN ('text', 'files') THEN coalesce(h.value, '') \
              ELSE '' END) LIKE ?{p} ESCAPE '\\' OR coalesce(h.note, '') LIKE ?{p} ESCAPE '\\')"
        ));
    }
}

fn split_search_terms(query: &str) -> Vec<String> {
    query
        .trim()
        .split_whitespace()
        .filter_map(|raw_tok| {
            let cleaned: String = raw_tok.chars().filter(|&c| c != '\0').collect();
            if cleaned.is_empty() {
                None
            } else {
                Some(cleaned)
            }
        })
        .take(LIKE_MAX_TERMS)
        .collect()
}

fn build_search_plan(query: &str) -> SearchPlan {
    let terms = split_search_terms(query);
    if terms.is_empty() {
        return SearchPlan::None;
    }

    if terms.iter().all(|tok| tok.chars().count() >= 3) {
        let expr = terms
            .iter()
            .map(|tok| format!("\"{}\"", tok.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" ");
        SearchPlan::Fts(expr)
    } else {
        let patterns = terms.iter().map(|t| escape_like_pattern(t)).collect();
        SearchPlan::Like(patterns)
    }
}

/// 将任意用户输入安全转换为 SQLite FTS5 `trigram` 子串检索表达式（每个词项长度 >= 3 时加双引号并转义内部 `"`，
/// 禁用 FTS5 的 `OR/AND/NOT/NEAR` 关键字、列过滤 `:`、排除 `-` 等语法，绝不抛出语法错误）。
#[cfg(test)]
fn build_safe_fts_query(query: &str) -> Option<String> {
    match build_search_plan(query) {
        SearchPlan::Fts(expr) => Some(expr),
        _ => None,
    }
}

fn escape_like_pattern(term: &str) -> String {
    let mut out = String::with_capacity(term.len() + 2);
    out.push('%');
    for ch in term.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.push('%');
    out
}

fn compute_fts_search<'a>(clip_type: ClipType, value: &'a str, search: &'a str) -> &'a str {
    if !search.is_empty() {
        truncate_chars_str(search, FTS_SEARCH_MAX_CHARS)
    } else if matches!(clip_type, ClipType::Text | ClipType::Files) {
        truncate_chars_str(value, FTS_SEARCH_MAX_CHARS)
    } else {
        ""
    }
}

fn insert_fts_row(
    tx: &Transaction<'_>,
    rowid: i64,
    id: &str,
    search_text: &str,
    note_text: &str,
) -> Result<(), String> {
    let rowid_occupied: bool = tx
        .query_row(
            "SELECT 1 FROM history_fts WHERE rowid = ?1 LIMIT 1",
            params![rowid],
            |_| Ok(()),
        )
        .optional()
        .map_err(|e| format!("检查 FTS rowid 失败: {e}"))?
        .is_some();

    if rowid_occupied {
        tx.execute(
            "INSERT INTO history_fts (item_id, search_text, note_text) VALUES (?1, ?2, ?3)",
            params![id, search_text, note_text],
        )
        .map_err(|e| format!("写入 FTS 索引失败: {e}"))?;
    } else {
        tx.execute(
            "INSERT INTO history_fts (rowid, item_id, search_text, note_text) VALUES (?1, ?2, ?3, ?4)",
            params![rowid, id, search_text, note_text],
        )
        .map_err(|e| format!("写入 FTS 索引失败: {e}"))?;
    }
    Ok(())
}

fn delete_fts_row(tx: &Transaction<'_>, rowid: i64, id: &str) -> Result<(), String> {
    let removed = tx
        .execute(
            "DELETE FROM history_fts WHERE rowid = ?1 AND item_id = ?2",
            params![rowid, id],
        )
        .map_err(|e| format!("按 rowid 删除 FTS 索引失败: {e}"))?;
    if removed == 0 {
        tx.execute("DELETE FROM history_fts WHERE item_id = ?1", params![id])
            .map_err(|e| format!("按 item_id 删除 FTS 索引失败: {e}"))?;
    }
    Ok(())
}

fn replace_fts_row(
    tx: &Transaction<'_>,
    rowid: i64,
    id: &str,
    search_text: &str,
    note_text: &str,
) -> Result<(), String> {
    delete_fts_row(tx, rowid, id)?;
    insert_fts_row(tx, rowid, id, search_text, note_text)
}

/// 生成 21 字符 URL 安全随机 ID（126-bit 熵，长度与形态对齐 EcoPaste nanoid）。
fn generate_clip_id() -> String {
    const ALPHABET: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_-";
    let bits = u128::from_be_bytes(*uuid::Uuid::new_v4().as_bytes());
    let mut out = String::with_capacity(21);
    for i in 0..21 {
        let idx = ((bits >> (i * 6)) & 0x3F) as usize;
        out.push(ALPHABET[idx] as char);
    }
    out
}

fn escape_like_suffix(sep: char, fname: &str) -> String {
    let mut out = String::with_capacity(fname.len() + 4);
    out.push('%');
    if sep == '\\' {
        out.push_str("\\\\");
    } else {
        out.push(sep);
    }
    for ch in fname.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn is_image_referenced_in_tx(tx: &Transaction<'_>, fname: &str) -> Result<bool, String> {
    let win_suffix = escape_like_suffix('\\', fname);
    let unix_suffix = escape_like_suffix('/', fname);
    let exists: i64 = tx
        .query_row(
            "SELECT EXISTS( \
                SELECT 1 FROM history \
                WHERE type = 'image' \
                  AND (value = ?1 OR value LIKE ?2 ESCAPE '\\' OR value LIKE ?3 ESCAPE '\\') \
            )",
            params![fname, &win_suffix, &unix_suffix],
            |row| row.get(0),
        )
        .map_err(|e| format!("检查图片引用计数失败: {e}"))?;
    Ok(exists != 0)
}

fn delete_rows_in_tx(
    tx: &Transaction<'_>,
    targets: &[(i64, String, String, String)],
    candidate_images: &mut Vec<String>,
    candidate_seen: &mut HashSet<String>,
) -> Result<(), String> {
    if targets.is_empty() {
        return Ok(());
    }
    let mut stmt_del_history = tx
        .prepare("DELETE FROM history WHERE rowid = ?1")
        .map_err(|e| format!("编译 history 批量删除语句失败: {e}"))?;
    let mut stmt_del_dedup = tx
        .prepare("DELETE FROM history_dedup WHERE item_id = ?1")
        .map_err(|e| format!("编译 history_dedup 批量删除语句失败: {e}"))?;

    for (rowid, id, raw_type, value) in targets {
        stmt_del_history
            .execute(params![rowid])
            .map_err(|e| format!("删除 history 条目 {id} 失败: {e}"))?;
        delete_fts_row(tx, *rowid, id)?;
        stmt_del_dedup
            .execute(params![id])
            .map_err(|e| format!("删除去重索引 {id} 失败: {e}"))?;
        if ClipType::from_db_str(raw_type) == ClipType::Image {
            if let Some(fname) = extract_image_filename(value) {
                if candidate_seen.insert(fname.clone()) {
                    candidate_images.push(fname);
                }
            }
        }
    }
    Ok(())
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = (y as i64) - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let d = d as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y as i32, m as u32, d as u32)
}

fn retention_cutoff_string(retention_days: u32) -> String {
    let (y, mo, d, h, mi, s) = now_local_parts();
    let cur_days = days_from_civil(y, mo, d);
    let clamped_days = retention_days.min(36500) as i64;
    let (cy, cmo, cd) = civil_from_days(cur_days - clamped_days);
    format!("{cy:04}-{cmo:02}-{cd:02} {h:02}:{mi:02}:{s:02}")
}

/// 按 Unicode 字符数截断字符串，语义与 SQLite `substr(s, 1, max_chars)` 完全一致。
pub(crate) fn truncate_chars_str(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

/// 从图片路径或纯文件名中提取干净的文件名（兼容 Windows `\` 与 Unix `/`），
/// 严格过滤 `..`、盘符相对路径与 NTFS ADS 冒号等危险片段。
pub(crate) fn extract_image_filename(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let last = trimmed
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .map(str::trim)?;
    if last.is_empty()
        || last == "."
        || last == ".."
        || last.contains(':')
        || last.contains('\0')
    {
        return None;
    }
    let mut comps = Path::new(last).components();
    let fname = match (comps.next(), comps.next()) {
        (Some(Component::Normal(name)), None) => name.to_str()?.trim(),
        _ => return None,
    };
    if fname.is_empty() || fname == "." || fname == ".." {
        return None;
    }
    Some(fname.to_string())
}

/// 将任意形态的图片 `value` 安全归一化到 `images_dir` 下的直接子路径，
/// 彻底杜绝绝对路径、`..` 遍历与盘符逃逸。
pub fn resolve_safe_image_path(images_dir: &Path, value: &str) -> Option<PathBuf> {
    let fname = extract_image_filename(value)?;
    Some(images_dir.join(fname))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST_PREVIEW_MAX_CHARS: usize = 2048;

    fn make_text_clip(value: &str, time: &str) -> NewClip {
        NewClip {
            id: None,
            clip_type: ClipType::Text,
            group: ClipGroup::Text,
            value: value.to_string(),
            search: value.to_string(),
            count: value.chars().count() as i64,
            width: 0,
            height: 0,
            favorite: false,
            create_time: Some(time.to_string()),
            note: String::new(),
            subtype: String::new(),
        }
    }

    #[test]
    fn schema_compatible_with_ecopaste_and_syncs_fts() {
        let dir = std::env::temp_dir().join(format!(
            "ecorust_db_compat_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("EcoPaste.db");

        // 模拟原版 EcoPaste 0.5.0 数据库（不含 history_fts，且包含 NULL 可空列与 REAL 数值）
        {
            let raw = Connection::open(&db_path).unwrap();
            raw.execute_batch(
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
                INSERT INTO history (id, type, [group], value, search, count, width, height, favorite, createTime, note, subtype)
                VALUES
                    ('legacy_1', 'text', 'text', 'Rust native clipboard', 'Rust native clipboard', 21.0, NULL, NULL, 1, '2026-12-19 10:00:00', NULL, NULL),
                    ('legacy_2', 'image', 'image', 'shot_01.png', '', 1024, 800, 600, 0, '2026-12-19 11:00:00', '截图备注', NULL);",
            )
            .unwrap();
        }

        let db = HistoryDb::open(&db_path).unwrap();
        let counts = db.group_counts().unwrap();
        assert_eq!(counts.all, 2);
        assert_eq!(counts.text, 1);
        assert_eq!(counts.image, 1);
        assert_eq!(counts.favorite, 1);

        // 打开时自动同步 FTS，可直接检索原库记录
        let hits = db
            .query_list(&ListFilter {
                tab: CategoryTab::All,
                query: "native".to_string(),
                limit: 20,
                offset: 0,
            })
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "legacy_1");
        assert!(hits[0].favorite);

        db.checkpoint_passive();
        drop(db);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn upsert_and_auto_sort_dedup() {
        let db = HistoryDb::open_in_memory().unwrap();

        let (id1, dup1) = db
            .upsert_clip(&make_text_clip("hello world", "2026-12-19 09:00:00"), true)
            .unwrap();
        assert!(!dup1);
        assert_eq!(id1.len(), 21);

        let (id2, dup2) = db
            .upsert_clip(&make_text_clip("second clip", "2026-12-19 09:05:00"), true)
            .unwrap();
        assert!(!dup2);

        // auto_sort = true 再次写入相同内容应复用 id1 并更新 createTime 置顶
        let (id1_again, dup_again) = db
            .upsert_clip(&make_text_clip("hello world", "2026-12-19 09:10:00"), true)
            .unwrap();
        assert!(dup_again);
        assert_eq!(id1_again, id1);

        let items = db.query_list(&ListFilter::default()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, id1);
        assert_eq!(items[0].create_time, "2026-12-19 09:10:00");
        assert_eq!(items[1].id, id2);

        // auto_sort = false 应新建独立记录
        let (id3, dup3) = db
            .upsert_clip(&make_text_clip("hello world", "2026-12-19 09:15:00"), false)
            .unwrap();
        assert!(!dup3);
        assert_ne!(id3, id1);
        assert_eq!(db.group_counts().unwrap().all, 3);

        // 图片仅在文件名相同时去重
        let img1 = NewClip {
            id: None,
            clip_type: ClipType::Image,
            group: ClipGroup::Image,
            value: "img_a.png".to_string(),
            search: String::new(),
            count: 2048,
            width: 640,
            height: 480,
            favorite: false,
            create_time: Some("2026-12-19 09:20:00".to_string()),
            note: String::new(),
            subtype: String::new(),
        };
        let (img_id, img_dup) = db.upsert_clip(&img1, true).unwrap();
        assert!(!img_dup);
        let (img_id2, img_dup2) = db.upsert_clip(&img1, true).unwrap();
        assert!(img_dup2);
        assert_eq!(img_id2, img_id);
    }

    #[test]
    fn list_query_truncates_large_blobs_while_full_item_is_complete() {
        let db = HistoryDb::open_in_memory().unwrap();
        let big_html = format!("<div>{}</div>", "中".repeat(4000));
        let big_search = "A".repeat(3500);
        let (html_id, _) = db
            .upsert_clip(
                &NewClip {
                    id: None,
                    clip_type: ClipType::Html,
                    group: ClipGroup::Text,
                    value: big_html.clone(),
                    search: big_search.clone(),
                    count: big_search.len() as i64,
                    width: 0,
                    height: 0,
                    favorite: false,
                    create_time: Some("2026-12-19 10:00:00".to_string()),
                    note: String::new(),
                    subtype: String::new(),
                },
                true,
            )
            .unwrap();

        let big_files = serde_json::to_string(
            &(0..120)
                .map(|i| format!(r"D:\Workspace\very_long_folder_name\file_{i:04}.txt"))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(big_files.len() > LIST_PREVIEW_MAX_CHARS);
        let (files_id, _) = db
            .upsert_clip(
                &NewClip {
                    id: None,
                    clip_type: ClipType::Files,
                    group: ClipGroup::Files,
                    value: big_files.clone(),
                    search: "file_0001.txt".to_string(),
                    count: 120,
                    width: 0,
                    height: 0,
                    favorite: false,
                    create_time: Some("2026-12-19 10:05:00".to_string()),
                    note: String::new(),
                    subtype: String::new(),
                },
                true,
            )
            .unwrap();

        let list = db.query_list(&ListFilter::default()).unwrap();
        let files_row = list.iter().find(|i| i.id == files_id).unwrap();
        assert!(!files_row.is_truncated);
        assert_eq!(files_row.value, big_files);

        let html_row = list.iter().find(|i| i.id == html_id).unwrap();
        assert!(html_row.is_truncated);
        assert_eq!(html_row.value.chars().count(), LIST_PREVIEW_MAX_CHARS);
        assert_eq!(html_row.search.chars().count(), LIST_PREVIEW_MAX_CHARS);

        let full = db.get_full_item(&html_id).unwrap().unwrap();
        assert!(!full.is_truncated);
        assert_eq!(full.value, big_html);
        assert_eq!(full.search, big_search);
    }

    #[test]
    fn search_supports_fts5_cjk_punctuation_emails_without_syntax_errors() {
        let db = HistoryDb::open_in_memory().unwrap();

        db.upsert_clip(
            &make_text_clip("alice@gmail.com", "2026-12-19 10:01:00"),
            false,
        )
        .unwrap();
        db.upsert_clip(
            &make_text_clip(
                "https://github.com/rust-lang/rust?tab=readme",
                "2026-12-19 10:02:00",
            ),
            false,
        )
        .unwrap();
        db.upsert_clip(
            &make_text_clip("明天上午去北京开会讨论架构方案", "2026-12-19 10:03:00"),
            false,
        )
        .unwrap();
        db.upsert_clip(
            &make_text_clip("EcoRust clipboard engine progress 100%_ok", "2026-12-19 10:04:00"),
            false,
        )
        .unwrap();
        db.upsert_clip(
            &make_text_clip("EcoRust clipboard engine progress 10099Xok", "2026-12-19 10:05:00"),
            false,
        )
        .unwrap();

        // FTS5 前缀搜索
        let r = db
            .query_list(&ListFilter {
                tab: CategoryTab::All,
                query: "ecorust clip".to_string(),
                limit: 20,
                offset: 0,
            })
            .unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(db.count_filtered(CategoryTab::All, "ecorust clip").unwrap(), 2);

        // 邮箱与带标点搜索
        let r = db
            .query_list(&ListFilter {
                tab: CategoryTab::All,
                query: "gmail.com".to_string(),
                limit: 20,
                offset: 0,
            })
            .unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].value, "alice@gmail.com");

        // URL 搜索
        let r = db
            .query_list(&ListFilter {
                tab: CategoryTab::All,
                query: "https://github.com/rust-lang".to_string(),
                limit: 20,
                offset: 0,
            })
            .unwrap();
        assert_eq!(r.len(), 1);

        // 单字、双字及句中中文搜索
        for q in ["北", "北京", "讨论架构"] {
            let hits = db
                .query_list(&ListFilter {
                    tab: CategoryTab::All,
                    query: q.to_string(),
                    limit: 20,
                    offset: 0,
                })
                .unwrap();
            assert_eq!(hits.len(), 1, "中文关键词 `{q}` 应当命中");
            assert_eq!(db.count_filtered(CategoryTab::All, q).unwrap(), 1);
        }

        // trigram 精确子串与 LIKE 通配符转义：`100%_ok` 与短词 `%_` 均不得误匹配 `10099Xok`
        for esc_q in ["100%_ok", "%_"] {
            let escaped_hits = db
                .query_list(&ListFilter {
                    tab: CategoryTab::All,
                    query: esc_q.to_string(),
                    limit: 20,
                    offset: 0,
                })
                .unwrap();
            assert_eq!(escaped_hits.len(), 1, "通配符转义查询 `{esc_q}` 应只命中 1 条");
            assert!(escaped_hits[0].value.contains("100%_ok"));
        }

        // 各种高危 FTS5 特殊符号和保留关键字绝不报错
        for tricky in [
            "OR",
            "AND",
            "NOT",
            "NEAR",
            "col:val",
            "\"unclosed",
            "\"\"\"",
            "-foo --bar",
            "a/b:c.d@e",
            r"D:\Softwares\EcoRust",
            "***:::",
        ] {
            let _ = db
                .query_list(&ListFilter {
                    tab: CategoryTab::All,
                    query: tricky.to_string(),
                    limit: 20,
                    offset: 0,
                })
                .unwrap();
            let _ = db.count_filtered(CategoryTab::All, tricky).unwrap();
        }
    }

    #[test]
    fn favorite_note_ocr_touch_delete_and_group_counts() {
        let db = HistoryDb::open_in_memory().unwrap();

        let (text_id, _) = db
            .upsert_clip(&make_text_clip("plain note target", "2026-12-19 08:00:00"), true)
            .unwrap();
        let (img_id, _) = db
            .upsert_clip(
                &NewClip {
                    id: None,
                    clip_type: ClipType::Image,
                    group: ClipGroup::Image,
                    value: r"D:\EcoPaste\images\receipt_99.png".to_string(),
                    search: String::new(),
                    count: 4096,
                    width: 1200,
                    height: 900,
                    favorite: false,
                    create_time: Some("2026-12-19 08:05:00".to_string()),
                    note: String::new(),
                    subtype: String::new(),
                },
                true,
            )
            .unwrap();

        // 收藏切换
        assert!(db.toggle_favorite(&text_id).unwrap());
        assert_eq!(db.group_counts().unwrap().favorite, 1);
        assert!(!db.toggle_favorite(&text_id).unwrap());
        assert_eq!(db.group_counts().unwrap().favorite, 0);
        assert!(db.toggle_favorite(&img_id).unwrap());

        // 更新备注并检索
        db.update_note(&text_id, "季度财务报表密钥").unwrap();
        let note_hits = db
            .query_list(&ListFilter {
                tab: CategoryTab::Text,
                query: "财务报表".to_string(),
                limit: 10,
                offset: 0,
            })
            .unwrap();
        assert_eq!(note_hits.len(), 1);
        assert_eq!(note_hits[0].id, text_id);
        assert_eq!(note_hits[0].note, "季度财务报表密钥");

        // 更新图片 OCR 文本并检索
        db.update_search_text(&img_id, "Invoice Total USD 299").unwrap();
        let ocr_hits = db
            .query_list(&ListFilter {
                tab: CategoryTab::Image,
                query: "invoice".to_string(),
                limit: 10,
                offset: 0,
            })
            .unwrap();
        assert_eq!(ocr_hits.len(), 1);
        assert_eq!(ocr_hits[0].id, img_id);

        // touch_create_time 调整顺序
        db.touch_create_time(&text_id, "2026-12-19 23:59:59").unwrap();
        let ordered = db.query_list(&ListFilter::default()).unwrap();
        assert_eq!(ordered[0].id, text_id);

        // 删除图片返回干净文件名；删除文本返回 None
        let deleted_img = db.delete_item(&img_id).unwrap();
        assert_eq!(deleted_img.as_deref(), Some("receipt_99.png"));
        let deleted_txt = db.delete_item(&text_id).unwrap();
        assert_eq!(deleted_txt, None);

        // 幂等重复删除
        assert_eq!(db.delete_item(&img_id).unwrap(), None);

        let final_counts = db.group_counts().unwrap();
        assert_eq!(final_counts, GroupCounts::default());
        assert_eq!(db.count_filtered(CategoryTab::All, "invoice").unwrap(), 0);
    }

    #[test]
    fn bulk_import_skips_duplicate_id_and_value() {
        let db = HistoryDb::open_in_memory().unwrap();
        let batch = vec![
            NewClip {
                id: Some("dup_id_1".to_string()),
                ..make_text_clip("alpha text", "2026-12-19 10:00:00")
            },
            NewClip {
                id: Some("dup_id_1".to_string()),
                ..make_text_clip("different text same id", "2026-12-19 10:01:00")
            },
            NewClip {
                id: Some("other_id_2".to_string()),
                ..make_text_clip("alpha text", "2026-12-19 10:02:00")
            },
            NewClip {
                id: Some("unique_3".to_string()),
                ..make_text_clip("beta text", "2026-12-19 10:03:00")
            },
        ];

        let (ins, skip) = db.bulk_import_rows(&batch).unwrap();
        assert_eq!(ins, 2);
        assert_eq!(skip, 2);

        // 再次导入同一批应全量跳过
        let (ins2, skip2) = db.bulk_import_rows(&batch).unwrap();
        assert_eq!(ins2, 0);
        assert_eq!(skip2, 4);
        assert_eq!(db.count_filtered(CategoryTab::All, "beta").unwrap(), 1);
    }

    #[test]
    fn fts_query_builder_never_fails_sqlite_match_parser() {
        let db = HistoryDb::open_in_memory().unwrap();
        db.upsert_clip(&make_text_clip("foo bar baz", "2026-12-19 10:00:00"), false)
            .unwrap();
        let conn = db.lock_conn().unwrap();
        for raw in [
            "col:val",
            "\"unclosed",
            "\"\"\"foo\"\"\"",
            "-foo --bar",
            "a/b:c.d@e",
            "OR AND NOT NEAR",
            "AND NOT NEAR",
            "***:::",
            "\"\"\"",
            "foo\0bar",
        ] {
            if let Some(expr) = build_safe_fts_query(raw) {
                let cnt: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM history_fts WHERE history_fts MATCH ?1",
                        params![expr],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert!(cnt >= 0);
            }
        }
    }

    #[test]
    fn trigram_search_infix_cjk_short_terms_and_no_html_or_image_pollution() {
        let db = HistoryDb::open_in_memory().unwrap();

        let (text_id, _) = db
            .upsert_clip(
                &make_text_clip("EcoPaste 中文架构设计文档", "2026-12-19 10:00:00"),
                false,
            )
            .unwrap();
        let (url_id, _) = db
            .upsert_clip(
                &make_text_clip("http://127.0.0.1:3100/health", "2026-12-19 10:01:00"),
                false,
            )
            .unwrap();
        let (mail_id, _) = db
            .upsert_clip(&make_text_clip("a@b.com", "2026-12-19 10:02:00"), false)
            .unwrap();
        let (html_id, _) = db
            .upsert_clip(
                &NewClip {
                    id: None,
                    clip_type: ClipType::Html,
                    group: ClipGroup::Text,
                    value: "<div style=\"color:red\">hidden_markup_token</div>".to_string(),
                    search: "干净正文内容".to_string(),
                    count: 6,
                    width: 0,
                    height: 0,
                    favorite: false,
                    create_time: Some("2026-12-19 10:03:00".to_string()),
                    note: String::new(),
                    subtype: String::new(),
                },
                false,
            )
            .unwrap();
        let (_img_id, _) = db
            .upsert_clip(
                &NewClip {
                    id: None,
                    clip_type: ClipType::Image,
                    group: ClipGroup::Image,
                    value: "f47ac10b-58cc-4372-a567-0e02b2c3d479.png".to_string(),
                    search: String::new(),
                    count: 1024,
                    width: 100,
                    height: 100,
                    favorite: false,
                    create_time: Some("2026-12-19 10:04:00".to_string()),
                    note: String::new(),
                    subtype: String::new(),
                },
                false,
            )
            .unwrap();

        // 3+ 字中文、英文中缀、URL、邮箱均走 trigram FTS
        assert!(matches!(build_search_plan("paste"), SearchPlan::Fts(_)));
        assert!(matches!(build_search_plan("架构设计"), SearchPlan::Fts(_)));
        assert!(matches!(
            build_search_plan("http://127.0.0.1:3100"),
            SearchPlan::Fts(_)
        ));
        assert!(matches!(build_search_plan("a@b.com"), SearchPlan::Fts(_)));

        // 1~2 字短词走紧凑 history_fts LIKE
        assert!(matches!(build_search_plan("pa"), SearchPlan::Like(_)));
        assert!(matches!(build_search_plan("中"), SearchPlan::Like(_)));

        let hit_infix = db
            .query_list(&ListFilter {
                tab: CategoryTab::All,
                query: "paste".to_string(),
                limit: 20,
                offset: 0,
            })
            .unwrap();
        assert_eq!(hit_infix.len(), 1);
        assert_eq!(hit_infix[0].id, text_id);

        let hit_cjk3 = db
            .query_list(&ListFilter {
                tab: CategoryTab::All,
                query: "架构设计".to_string(),
                limit: 20,
                offset: 0,
            })
            .unwrap();
        assert_eq!(hit_cjk3.len(), 1);
        assert_eq!(hit_cjk3[0].id, text_id);

        let hit_url = db
            .query_list(&ListFilter {
                tab: CategoryTab::All,
                query: "http://127.0.0.1:3100".to_string(),
                limit: 20,
                offset: 0,
            })
            .unwrap();
        assert_eq!(hit_url.len(), 1);
        assert_eq!(hit_url[0].id, url_id);

        let hit_mail = db
            .query_list(&ListFilter {
                tab: CategoryTab::All,
                query: "a@b.com".to_string(),
                limit: 20,
                offset: 0,
            })
            .unwrap();
        assert_eq!(hit_mail.len(), 1);
        assert_eq!(hit_mail[0].id, mail_id);

        for short_q in ["pa", "中"] {
            let hits = db
                .query_list(&ListFilter {
                    tab: CategoryTab::All,
                    query: short_q.to_string(),
                    limit: 20,
                    offset: 0,
                })
                .unwrap();
            assert_eq!(hits.len(), 1, "短词 `{short_q}` 应命中");
            assert_eq!(hits[0].id, text_id);
            assert_eq!(db.count_filtered(CategoryTab::All, short_q).unwrap(), 1);
        }

        // HTML 源码标签与图片 UUID 文件名绝不污染 FTS 或 LIKE 搜索
        for noise in ["style", "hidden_markup", "di", "f47ac10b", "png", "pn"] {
            let hits = db
                .query_list(&ListFilter {
                    tab: CategoryTab::All,
                    query: noise.to_string(),
                    limit: 20,
                    offset: 0,
                })
                .unwrap();
            assert!(hits.is_empty(), "噪声词 `{noise}` 不应命中 HTML 源码或图片文件名");
            assert_eq!(db.count_filtered(CategoryTab::All, noise).unwrap(), 0);
        }

        // HTML 的干净 search 文本仍可正常被长词/短词命中
        for ok_q in ["干净正文", "干净"] {
            let hits = db
                .query_list(&ListFilter {
                    tab: CategoryTab::All,
                    query: ok_q.to_string(),
                    limit: 20,
                    offset: 0,
                })
                .unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].id, html_id);
        }
    }

    #[test]
    fn upgrades_legacy_unicode61_fts_to_trigram_and_rebuilds_dedup() {
        let dir = std::env::temp_dir().join(format!(
            "ecorust_db_upgrade_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("EcoPaste.db");

        {
            let raw = Connection::open(&db_path).unwrap();
            raw.execute_batch(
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
                CREATE VIRTUAL TABLE history_fts USING fts5(
                    item_id UNINDEXED,
                    search_text,
                    note_text,
                    tokenize='unicode61 remove_diacritics 2'
                );
                INSERT INTO history (id, type, [group], value, search, count, width, height, favorite, createTime, note, subtype)
                VALUES ('old_1', 'text', 'text', 'EcoPaste 架构升级测试', 'EcoPaste 架构升级测试', 15, 0, 0, 0, '2026-12-19 10:00:00', '', '');
                INSERT INTO history_fts (rowid, item_id, search_text, note_text)
                SELECT rowid, id, search, note FROM history;",
            )
            .unwrap();
        }

        let db = HistoryDb::open(&db_path).unwrap();

        {
            let conn = db.lock_conn().unwrap();
            let fts_sql: String = conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'history_fts'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(fts_sql.to_ascii_lowercase().contains("trigram"));

            let dedup_cnt: i64 = conn
                .query_row("SELECT COUNT(*) FROM history_dedup", [], |r| r.get(0))
                .unwrap();
            assert_eq!(dedup_cnt, 1);
        }

        // trigram 英文中缀检索应立即可用
        let hits = db
            .query_list(&ListFilter {
                tab: CategoryTab::All,
                query: "paste".to_string(),
                limit: 10,
                offset: 0,
            })
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "old_1");

        // history_dedup 补建后 auto_sort 去重直接复用旧记录
        let (dup_id, is_dup) = db
            .upsert_clip(
                &make_text_clip("EcoPaste 架构升级测试", "2026-12-19 12:00:00"),
                true,
            )
            .unwrap();
        assert!(is_dup);
        assert_eq!(dup_id, "old_1");

        drop(db);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_item_respects_image_reference_count() {
        let db = HistoryDb::open_in_memory().unwrap();

        let mk_img = |val: &str, time: &str| NewClip {
            id: None,
            clip_type: ClipType::Image,
            group: ClipGroup::Image,
            value: val.to_string(),
            search: String::new(),
            count: 512,
            width: 64,
            height: 64,
            favorite: false,
            create_time: Some(time.to_string()),
            note: String::new(),
            subtype: String::new(),
        };

        let (id1, _) = db
            .upsert_clip(&mk_img("shared_shot_01.png", "2026-12-19 10:00:00"), false)
            .unwrap();
        let (id2, _) = db
            .upsert_clip(
                &mk_img(r"D:\OldEcoPaste\images\shared_shot_01.png", "2026-12-19 10:01:00"),
                false,
            )
            .unwrap();
        let (id3, _) = db
            .upsert_clip(
                &mk_img("/backup/images/shared_shot_01.png", "2026-12-19 10:02:00"),
                false,
            )
            .unwrap();
        // 下划线通配符边界对照项：不得误认为引用了 shared_shot_01.png
        let (id_other, _) = db
            .upsert_clip(&mk_img("shared_shotX01.png", "2026-12-19 10:03:00"), false)
            .unwrap();

        assert_eq!(db.delete_item(&id1).unwrap(), None);
        assert_eq!(db.delete_item(&id2).unwrap(), None);
        assert_eq!(
            db.delete_item(&id3).unwrap().as_deref(),
            Some("shared_shot_01.png")
        );
        assert_eq!(
            db.delete_item(&id_other).unwrap().as_deref(),
            Some("shared_shotX01.png")
        );
    }

    #[test]
    fn resolve_safe_image_path_blocks_traversal_and_absolute_escape() {
        let images_dir = Path::new(r"D:\EcoRust\data\images");

        let p_traversal = resolve_safe_image_path(images_dir, r"..\..\secret.png").unwrap();
        assert_eq!(p_traversal, images_dir.join("secret.png"));
        assert_eq!(p_traversal.parent(), Some(images_dir));
        assert!(!p_traversal.to_string_lossy().contains(".."));

        let p_abs = resolve_safe_image_path(images_dir, r"C:\Windows\win.ini").unwrap();
        assert_eq!(p_abs, images_dir.join("win.ini"));
        assert_eq!(p_abs.parent(), Some(images_dir));
        assert_ne!(p_abs, Path::new(r"C:\Windows\win.ini"));

        let p_legacy =
            resolve_safe_image_path(images_dir, r"D:\OldEcoPaste\images\shot_01.png").unwrap();
        assert_eq!(p_legacy, images_dir.join("shot_01.png"));

        assert_eq!(resolve_safe_image_path(images_dir, ""), None);
        assert_eq!(resolve_safe_image_path(images_dir, "."), None);
        assert_eq!(resolve_safe_image_path(images_dir, ".."), None);
        assert_eq!(resolve_safe_image_path(images_dir, r"..\.."), None);
        assert_eq!(resolve_safe_image_path(images_dir, r"C:\"), None);
        assert_eq!(resolve_safe_image_path(images_dir, "C:secret.png"), None);
        assert_eq!(
            resolve_safe_image_path(images_dir, "shot.png:Zone.Identifier"),
            None
        );
    }

    #[test]
    fn prune_retention_protects_favorites_and_shared_images() {
        let db = HistoryDb::open_in_memory().unwrap();

        let (fav_old_img, _) = db
            .upsert_clip(
                &NewClip {
                    id: None,
                    clip_type: ClipType::Image,
                    group: ClipGroup::Image,
                    value: "shared_fav.png".to_string(),
                    search: String::new(),
                    count: 100,
                    width: 10,
                    height: 10,
                    favorite: true,
                    create_time: Some("2020-01-01 00:00:00".to_string()),
                    note: String::new(),
                    subtype: String::new(),
                },
                false,
            )
            .unwrap();
        let (_expired_shared_img, _) = db
            .upsert_clip(
                &NewClip {
                    id: None,
                    clip_type: ClipType::Image,
                    group: ClipGroup::Image,
                    value: "shared_fav.png".to_string(),
                    search: String::new(),
                    count: 100,
                    width: 10,
                    height: 10,
                    favorite: false,
                    create_time: Some("2020-01-01 00:01:00".to_string()),
                    note: String::new(),
                    subtype: String::new(),
                },
                false,
            )
            .unwrap();
        let (_expired_orphan_img, _) = db
            .upsert_clip(
                &NewClip {
                    id: None,
                    clip_type: ClipType::Image,
                    group: ClipGroup::Image,
                    value: "expired_orphan.png".to_string(),
                    search: String::new(),
                    count: 100,
                    width: 10,
                    height: 10,
                    favorite: false,
                    create_time: Some("2020-01-01 00:02:00".to_string()),
                    note: String::new(),
                    subtype: String::new(),
                },
                false,
            )
            .unwrap();
        let (fav_fresh_txt, _) = db
            .upsert_clip(
                &NewClip {
                    favorite: true,
                    ..make_text_clip("收藏保留文本", "2099-01-01 00:00:00")
                },
                false,
            )
            .unwrap();
        let (fresh_1, _) = db
            .upsert_clip(&make_text_clip("新鲜文本一", "2099-01-01 00:00:01"), false)
            .unwrap();
        let (fresh_2, _) = db
            .upsert_clip(&make_text_clip("新鲜文本二", "2099-01-01 00:00:02"), false)
            .unwrap();
        let (fresh_3, _) = db
            .upsert_clip(&make_text_clip("新鲜文本三", "2099-01-01 00:00:03"), false)
            .unwrap();

        // 两者均为 0 时不清理
        assert!(db.prune_retention(0, 0).unwrap().is_empty());
        assert_eq!(db.group_counts().unwrap().all, 7);

        // 保留 30 天 + 最多 2 条非收藏记录：清理 2 条过期非收藏图 + 1 条最旧非收藏文本
        let orphans = db.prune_retention(2, 30).unwrap();
        assert_eq!(orphans, vec!["expired_orphan.png".to_string()]);

        // 收藏条目（含过期收藏图）全部存活，最新 2 条非收藏存活
        assert!(db.get_full_item(&fav_old_img).unwrap().is_some());
        assert!(db.get_full_item(&fav_fresh_txt).unwrap().is_some());
        assert!(db.get_full_item(&fresh_1).unwrap().is_none());
        assert!(db.get_full_item(&fresh_2).unwrap().is_some());
        assert!(db.get_full_item(&fresh_3).unwrap().is_some());

        let counts = db.group_counts().unwrap();
        assert_eq!(counts.all, 4);
        assert_eq!(counts.favorite, 2);
        assert_eq!(counts.image, 1);
        assert_eq!(counts.text, 3);

        // 验证 FTS 与 dedup 已同步清理
        assert_eq!(db.count_filtered(CategoryTab::All, "新鲜文本一").unwrap(), 0);
        assert_eq!(db.count_filtered(CategoryTab::All, "新鲜文本三").unwrap(), 1);
        {
            let conn = db.lock_conn().unwrap();
            let dedup_cnt: i64 = conn
                .query_row("SELECT COUNT(*) FROM history_dedup", [], |r| r.get(0))
                .unwrap();
            let fts_cnt: i64 = conn
                .query_row("SELECT COUNT(*) FROM history_fts", [], |r| r.get(0))
                .unwrap();
            assert_eq!(dedup_cnt, 4);
            assert_eq!(fts_cnt, 4);
        }
    }
}
