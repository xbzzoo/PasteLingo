//! 本地存储：SQLite 单表 `items` + 图片文件目录。
//!
//! ```text
//! <app_data_dir>/
//!   history.db               历史记录
//!   images/<hash>.png        图片原图，文件名即内容哈希，同一张图只存一份
//!   images/<hash>.thumb.png  大图的缩略图，列表里显示它
//! ```
//!
//! 历史多了也不卡，靠这几点：
//! - 列表按 `(updated_at, id)` 游标分页，不用 OFFSET，翻到多深都是一次索引定位；
//! - 列表要的东西（预览、字数、大小）入库时算好放在前面的小字段里，长文本和富文本原文放在最后两列，
//!   列表查询碰不到它们的溢出页；
//! - 一个覆盖索引包住时间、类型和大小：各类型计数、清理预估、空间统计都只扫索引，不回表。
//!
//! 搜索不建全文索引，见 [`Search`]。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Context;
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

const DB_FILE: &str = "history.db";
const IMAGES_DIR: &str = "images";
/// 列表里文本只回传前 N 个字符，长文本不必整段过 IPC。
const PREVIEW_CHARS: usize = 400;
/// 搜索时，命中处在前这么多行、这么多字以内，卡片上本来就看得到，预览不用变。
const VISIBLE_LINES: usize = 6;
const VISIBLE_CHARS: usize = 120;
/// 命中处靠后时预览从命中处附近开始，往前最多带这么多个字（不跨行）。
const SNIPPET_LEAD: usize = 20;

/// 存在 `PRAGMA user_version` 里。编号接着 MiniPaste 往下排：v2 是它最后的格式，
/// 所以 MiniPaste 的数据目录可以直接拿来用，打开时补上译文表就是 v3。
const SCHEMA_VERSION: i64 = 3;

const CREATE_ITEMS: &str = "
CREATE TABLE items (
    id         TEXT    PRIMARY KEY,
    kind       TEXT    NOT NULL,            -- text | image | files
    sub_kind   TEXT,                        -- 仅 text：url | email | color | path | html | rtf
    hash       TEXT    NOT NULL UNIQUE,
    width      INTEGER,
    height     INTEGER,
    char_count INTEGER NOT NULL DEFAULT 0,  -- text: 字符数；files: 文件个数
    bytes      INTEGER NOT NULL DEFAULT 0,  -- 占用估算：文本按 UTF-8 字节，图片按文件大小
    created_at INTEGER NOT NULL,            -- 毫秒时间戳
    updated_at INTEGER NOT NULL,            -- 最近一次复制或粘贴，列表按它倒序
    preview    TEXT    NOT NULL,            -- text: 前 400 字符；image: 列表显示的图片文件名；files: 全部路径
    content    TEXT    NOT NULL,            -- text: 纯文本；image: 原图文件名；files: 换行分隔的路径
    rich       TEXT                         -- html / rtf 原文，粘贴时与纯文本一起写回
);
CREATE INDEX idx_items_recent ON items (updated_at, id, kind, sub_kind, bytes);
";

/// 译文单独成表：同一条记录以后可以有多种目标语言，列表查询也不必背着它。
/// 原文内容不可变（hash 唯一），所以译文存下来就一直有效。
const CREATE_TRANSLATIONS: &str = "
CREATE TABLE translations (
    item_id    TEXT    NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    target     TEXT    NOT NULL,            -- 目标语言，见 core::language::Lang
    engine     TEXT    NOT NULL,            -- 翻译引擎 id
    text       TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (item_id, target)
) WITHOUT ROWID;
";

/// 待入库的一条记录。用 [`NewItem::text`] 等构造，派生字段（预览、字数、大小）在构造时算好。
#[derive(Debug)]
pub struct NewItem {
    pub kind: &'static str,
    pub sub_kind: Option<&'static str>,
    pub hash: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub char_count: i64,
    pub bytes: i64,
    pub preview: String,
    pub content: String,
    pub rich: Option<String>,
}

impl NewItem {
    pub fn text(
        content: String,
        sub_kind: Option<&'static str>,
        rich: Option<String>,
        hash: String,
    ) -> Self {
        Self {
            kind: "text",
            sub_kind,
            hash,
            width: None,
            height: None,
            char_count: content.chars().count() as i64,
            bytes: (content.len() + rich.as_ref().map_or(0, String::len)) as i64,
            preview: content.chars().take(PREVIEW_CHARS).collect(),
            content,
            rich,
        }
    }

    pub fn files(paths: &[String], hash: String) -> Self {
        let content = paths.join("\n");
        Self {
            kind: "files",
            sub_kind: None,
            hash,
            width: None,
            height: None,
            char_count: paths.len() as i64,
            bytes: content.len() as i64,
            preview: content.clone(),
            content,
            rich: None,
        }
    }

    /// `thumb` 为缩略图文件名（小图没有缩略图），`bytes` 为原图与缩略图文件大小之和。
    pub fn image(
        file_name: String,
        thumb: Option<String>,
        (width, height): (u32, u32),
        bytes: u64,
        hash: String,
    ) -> Self {
        Self {
            kind: "image",
            sub_kind: None,
            hash,
            width: Some(width),
            height: Some(height),
            char_count: 0,
            bytes: bytes as i64,
            preview: thumb.unwrap_or_else(|| file_name.clone()),
            content: file_name,
            rich: None,
        }
    }
}

/// 粘贴写回需要的字段。
pub struct StoredItem {
    pub kind: String,
    pub sub_kind: Option<String>,
    pub content: String,
    pub rich: Option<String>,
}

/// 返回给前端的列表项。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemView {
    pub id: String,
    pub kind: String,
    pub sub_kind: Option<String>,
    /// text: 前 `PREVIEW_CHARS` 个字符；files: 换行分隔的全部路径。
    pub preview: String,
    /// text: 字符数；files: 文件个数。
    pub char_count: i64,
    pub image_path: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub updated_at: i64,
    pub translated: bool,
}

/// 面板顶部的类型筛选。与前端 `FILTERS` 一一对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    All,
    Text,
    Url,
    Color,
    Image,
    Files,
}

impl Filter {
    const ALL: [Filter; 6] = [
        Filter::All,
        Filter::Text,
        Filter::Url,
        Filter::Color,
        Filter::Image,
        Filter::Files,
    ];

    fn key(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Text => "text",
            Filter::Url => "url",
            Filter::Color => "color",
            Filter::Image => "image",
            Filter::Files => "files",
        }
    }

    /// 列表的 WHERE 和计数的 SUM 共用这一份条件，两边口径不会不一致。
    fn condition(self) -> &'static str {
        match self {
            Filter::All => "1",
            // 「文本」= 链接、颜色以外的所有文字（含邮箱、路径、富文本）
            Filter::Text => "kind = 'text' AND ifnull(sub_kind, '') NOT IN ('url', 'color')",
            Filter::Url => "kind = 'text' AND sub_kind = 'url'",
            Filter::Color => "kind = 'text' AND sub_kind = 'color'",
            Filter::Image => "kind = 'image'",
            Filter::Files => "kind = 'files'",
        }
    }
}

/// 分页游标：上一页最后一条的 `(updated_at, id)`。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cursor {
    pub updated_at: i64,
    pub id: String,
}

/// 搜索条件：按空白拆成几个词，每个词都要在内容里出现（不分先后）。
///
/// 不建全文索引，直接 LIKE：最多一万条，扫一遍也就几毫秒；FTS5 的 trigram 分词又搜不了
/// 两个字以内的词，中文最常搜的二字词恰好落在这里。LIKE 只对 ASCII 不分大小写，中文按原样匹配。
/// 图片没有可搜的文字，搜索时不出现。
#[derive(Debug, Clone)]
pub struct Search {
    /// 转成 ASCII 小写的词。LIKE 本来就不分 ASCII 大小写，小写版用来在原文里定位命中处。
    terms: Vec<String>,
}

impl Search {
    /// 全是空白时返回 None，等于不搜。
    pub fn parse(query: &str) -> Option<Self> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        (!terms.is_empty()).then_some(Self { terms })
    }

    /// WHERE 片段，占位符按顺序绑定 [`Search::patterns`]。每个词在原文或译文里出现都算命中。
    fn condition(&self) -> String {
        let mut sql = String::from("kind <> 'image'");
        for _ in &self.terms {
            sql.push_str(
                r" AND (content LIKE ? ESCAPE '\' OR EXISTS (SELECT 1 FROM translations t
                         WHERE t.item_id = items.id AND t.text LIKE ? ESCAPE '\'))",
            );
        }
        sql
    }

    fn patterns(&self) -> impl Iterator<Item = Value> + '_ {
        self.terms.iter().flat_map(|term| {
            let escaped = term
                .replace('\\', r"\\")
                .replace('%', r"\%")
                .replace('_', r"\_");
            let pattern = Value::Text(format!("%{escaped}%"));
            [pattern.clone(), pattern]
        })
    }

    fn matches(&self, content: &str) -> bool {
        let lower = content.to_ascii_lowercase();
        self.terms.iter().any(|term| lower.contains(term.as_str()))
    }

    /// 长文本的命中处可能在预览之外，卡片上就看不出为什么搜到它。命中处靠后时，
    /// 换成从命中处所在行开始（最多往前带 [`SNIPPET_LEAD`] 个字）的一段，前面加「…」。
    fn snippet(&self, content: &str) -> Option<String> {
        // ASCII 转小写不改变字节位置，找到的下标在原文里同样适用
        let lower = content.to_ascii_lowercase();
        let pos = self
            .terms
            .iter()
            .filter_map(|term| lower.find(term.as_str()))
            .min()?;
        let before = &content[..pos];
        if before.matches('\n').count() < VISIBLE_LINES && before.chars().count() < VISIBLE_CHARS {
            return None;
        }
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let lead_start = before
            .char_indices()
            .rev()
            .nth(SNIPPET_LEAD - 1)
            .map_or(0, |(i, _)| i);
        let rest: String = content[line_start.max(lead_start)..]
            .chars()
            .take(PREVIEW_CHARS)
            .collect();
        Some(format!("…{rest}"))
    }
}

/// 占用空间：数据库文件 + 图片文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub count: i64,
    pub bytes: u64,
}

pub struct Db {
    conn: Mutex<Connection>,
    images_dir: PathBuf,
    /// 内存数据库（测试）为 None。
    db_path: Option<PathBuf>,
}

impl Db {
    pub fn open(data_dir: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join(DB_FILE);
        let images_dir = data_dir.join(IMAGES_DIR);
        std::fs::create_dir_all(&images_dir).with_context(|| format!("create {images_dir:?}"))?;

        let conn = Connection::open(&path).with_context(|| format!("open sqlite at {path:?}"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        log::info!("history db at {path:?}");

        Self::with_connection(conn, images_dir, Some(path))
    }

    fn with_connection(
        mut conn: Connection,
        images_dir: PathBuf,
        db_path: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        // 外键默认是关的，不开的话删记录不会带走译文
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            images_dir,
            db_path,
        })
    }

    pub fn images_dir(&self) -> &Path {
        &self.images_dir
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 入库。同内容再次复制不新增行，只把它顶到最前（并以最新一次的富文本格式为准）；
    /// 之后按 `max_items` 淘汰最久未用的记录。返回这条记录的 id。
    pub fn upsert(&self, item: &NewItem, max_items: usize) -> anyhow::Result<String> {
        self.upsert_at(item, max_items, now_ms())
    }

    fn upsert_at(&self, item: &NewItem, max_items: usize, now: i64) -> anyhow::Result<String> {
        let conn = self.conn();
        let id: String = conn.query_row(
            "INSERT INTO items (id, kind, sub_kind, hash, width, height, char_count, bytes,
                                created_at, updated_at, preview, content, rich)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11, ?12)
             ON CONFLICT(hash) DO UPDATE SET
                updated_at = excluded.updated_at,
                sub_kind   = excluded.sub_kind,
                rich       = excluded.rich,
                bytes      = excluded.bytes
             RETURNING id",
            params![
                uuid::Uuid::new_v4().to_string(),
                item.kind,
                item.sub_kind,
                item.hash,
                item.width,
                item.height,
                item.char_count,
                item.bytes,
                now,
                item.preview,
                item.content,
                item.rich,
            ],
            |r| r.get(0),
        )?;

        let stale: Vec<(String, Option<String>, Option<String>)> = conn
            .prepare_cached(
                "SELECT id,
                        CASE WHEN kind = 'image' THEN content END,
                        CASE WHEN kind = 'image' THEN preview END
                 FROM items ORDER BY updated_at DESC, id DESC LIMIT -1 OFFSET ?1",
            )?
            .query_map([max_items as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<Result<_, _>>()?;
        for (id, content, preview) in stale {
            conn.execute("DELETE FROM items WHERE id = ?1", [&id])?;
            if let (Some(content), Some(preview)) = (content, preview) {
                self.remove_image_files(&content, &preview);
            }
        }
        Ok(id)
    }

    /// 存一份译文；同一目标语言重新翻译时覆盖。记录已被删除时什么也不做。
    pub fn save_translation(
        &self,
        item_id: &str,
        target: &str,
        engine: &str,
        text: &str,
    ) -> anyhow::Result<()> {
        self.conn().execute(
            "INSERT INTO translations (item_id, target, engine, text, created_at)
             SELECT id, ?2, ?3, ?4, ?5 FROM items WHERE id = ?1
             ON CONFLICT(item_id, target) DO UPDATE SET
                engine = excluded.engine, text = excluded.text, created_at = excluded.created_at",
            params![item_id, target, engine, text, now_ms()],
        )?;
        Ok(())
    }

    /// 已有的译文：`(引擎 id, 译文)`。
    pub fn translation(
        &self,
        item_id: &str,
        target: &str,
    ) -> anyhow::Result<Option<(String, String)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT engine, text FROM translations WHERE item_id = ?1 AND target = ?2",
                [item_id, target],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// 一页列表：`since` 之后、命中 `filter` 和 `search`、排在 `after` 之后的最多 `limit` 条，最近的在前。
    pub fn list(
        &self,
        since: i64,
        filter: Filter,
        search: Option<&Search>,
        after: Option<&Cursor>,
        limit: u32,
    ) -> anyhow::Result<Vec<ItemView>> {
        let mut sql = String::from(
            "SELECT id, kind, sub_kind, preview, char_count, width, height, updated_at,
                    (SELECT text FROM translations t WHERE t.item_id = items.id LIMIT 1)",
        );
        if search.is_some() {
            // 搜索时要从原文里截命中处附近的一段做预览（这些行 LIKE 时已经读过，不多花 IO）。
            // 链接和颜色卡片要把预览当完整的值解析（取域名、当背景色），不能截
            sql.push_str(
                ", CASE WHEN kind = 'text' AND ifnull(sub_kind, '') NOT IN ('url', 'color')
                        THEN content END",
            );
        }
        sql.push_str(&format!(
            " FROM items WHERE updated_at >= ? AND ({})",
            filter.condition()
        ));
        let mut args = vec![Value::from(since)];
        if let Some(search) = search {
            sql.push_str(" AND ");
            sql.push_str(&search.condition());
            args.extend(search.patterns());
        }
        if let Some(c) = after {
            sql.push_str(" AND (updated_at, id) < (?, ?)");
            args.extend([Value::from(c.updated_at), Value::from(c.id.clone())]);
        }
        sql.push_str(" ORDER BY updated_at DESC, id DESC LIMIT ?");
        args.push(Value::from(limit));

        let conn = self.conn();
        let mut stmt = conn.prepare_cached(&sql)?;
        let items = stmt
            .query_map(params_from_iter(args), |r| self.item_view(r, search))?
            .collect::<Result<_, _>>()?;
        Ok(items)
    }

    fn item_view(&self, r: &Row, search: Option<&Search>) -> rusqlite::Result<ItemView> {
        let kind: String = r.get(1)?;
        let mut preview: String = r.get(3)?;
        let image_path = (kind == "image").then(|| {
            self.images_dir
                .join(&preview)
                .to_string_lossy()
                .into_owned()
        });
        let translation: Option<String> = r.get(8)?;
        if let Some(search) = search {
            if let Some(content) = r.get::<_, Option<String>>(9)? {
                match &translation {
                    // 只在译文里命中：卡片换成显示译文，否则看不出为什么搜到它
                    Some(text) if !search.matches(&content) => {
                        preview = search
                            .snippet(text)
                            .unwrap_or_else(|| text.chars().take(PREVIEW_CHARS).collect());
                    }
                    _ => {
                        if let Some(snippet) = search.snippet(&content) {
                            preview = snippet;
                        }
                    }
                }
            }
        }
        Ok(ItemView {
            id: r.get(0)?,
            kind,
            sub_kind: r.get(2)?,
            preview,
            char_count: r.get(4)?,
            image_path,
            width: r.get(5)?,
            height: r.get(6)?,
            updated_at: r.get(7)?,
            translated: translation.is_some(),
        })
    }

    /// `since` 之后（命中 `search` 的）每个筛选类型各有多少条，一次扫描全部算出。
    /// 不搜索时只扫索引；搜索时要读原文，等于扫一遍表。
    pub fn counts(
        &self,
        since: i64,
        search: Option<&Search>,
    ) -> anyhow::Result<BTreeMap<&'static str, i64>> {
        let sums: Vec<String> = Filter::ALL
            .iter()
            .map(|f| format!("ifnull(sum({}), 0)", f.condition()))
            .collect();
        let mut sql = format!(
            "SELECT {} FROM items WHERE updated_at >= ?",
            sums.join(", ")
        );
        let mut args = vec![Value::from(since)];
        if let Some(search) = search {
            sql.push_str(" AND ");
            sql.push_str(&search.condition());
            args.extend(search.patterns());
        }
        let conn = self.conn();
        let values = conn
            .prepare_cached(&sql)?
            .query_row(params_from_iter(args), |r| {
                (0..Filter::ALL.len())
                    .map(|i| r.get::<_, i64>(i))
                    .collect::<Result<Vec<_>, _>>()
            })?;
        Ok(Filter::ALL.iter().map(|f| f.key()).zip(values).collect())
    }

    pub fn get(&self, id: &str) -> anyhow::Result<Option<StoredItem>> {
        let item = self
            .conn()
            .query_row(
                "SELECT kind, sub_kind, content, rich FROM items WHERE id = ?1",
                [id],
                |r| {
                    Ok(StoredItem {
                        kind: r.get(0)?,
                        sub_kind: r.get(1)?,
                        content: r.get(2)?,
                        rich: r.get(3)?,
                    })
                },
            )
            .optional()?;
        Ok(item)
    }

    /// 粘贴后把记录顶到最前。
    pub fn touch(&self, id: &str) -> anyhow::Result<()> {
        self.conn().execute(
            "UPDATE items SET updated_at = ?1 WHERE id = ?2",
            params![now_ms(), id],
        )?;
        Ok(())
    }

    pub fn delete(&self, id: &str) -> anyhow::Result<()> {
        let conn = self.conn();
        let image: Option<(String, String)> = conn
            .query_row(
                "SELECT content, preview FROM items WHERE id = ?1 AND kind = 'image'",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        conn.execute("DELETE FROM items WHERE id = ?1", [id])?;
        if let Some((content, preview)) = image {
            self.remove_image_files(&content, &preview);
        }
        Ok(())
    }

    /// 最近使用时间早于 `before` 的记录有多少条、大约占多少字节（清理前的确认提示用）。
    pub fn stats_before(&self, before: i64) -> anyhow::Result<(i64, u64)> {
        let (count, bytes): (i64, i64) = self.conn().query_row(
            "SELECT count(*), ifnull(sum(bytes), 0) FROM items WHERE updated_at < ?1",
            [before],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((count, bytes.max(0) as u64))
    }

    /// 删除最近使用时间早于 `before` 的记录及其图片，再 VACUUM 把空间真正还给磁盘。
    pub fn delete_before(&self, before: i64) -> anyhow::Result<usize> {
        let conn = self.conn();
        let images: Vec<(String, String)> = conn
            .prepare("SELECT content, preview FROM items WHERE kind = 'image' AND updated_at < ?1")?
            .query_map([before], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let deleted = conn.execute("DELETE FROM items WHERE updated_at < ?1", [before])?;

        // SQLite 删行只是把页标记为空闲，文件不会变小；不 VACUUM 的话「已占用」看起来纹丝不动
        conn.execute("VACUUM", [])?;
        if self.db_path.is_some() {
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        }
        drop(conn);

        for (content, preview) in images {
            self.remove_image_files(&content, &preview);
        }
        Ok(deleted)
    }

    /// 总条数，以及数据库文件（含 WAL）与图片文件加起来占的磁盘空间。
    pub fn usage(&self) -> anyhow::Result<Usage> {
        let (count, image_bytes): (i64, i64) = self.conn().query_row(
            "SELECT count(*), ifnull(sum(CASE WHEN kind = 'image' THEN bytes END), 0) FROM items",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let db_bytes: u64 = self.db_path.as_ref().map_or(0, |path| {
            ["", "-wal", "-shm"]
                .iter()
                .filter_map(|suffix| {
                    let mut file = path.clone().into_os_string();
                    file.push(suffix);
                    std::fs::metadata(file).ok()
                })
                .map(|m| m.len())
                .sum()
        });
        Ok(Usage {
            count,
            bytes: db_bytes + image_bytes.max(0) as u64,
        })
    }

    /// 图片文件名即哈希、表里 hash 唯一，所以删掉行后对应文件一定没人引用了。
    fn remove_image_files(&self, content: &str, preview: &str) {
        remove_file_quietly(&self.images_dir.join(content));
        if preview != content {
            remove_file_quietly(&self.images_dir.join(preview));
        }
    }
}

fn migrate(conn: &mut Connection) -> anyhow::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    anyhow::ensure!(
        version == 0 || (2..=SCHEMA_VERSION).contains(&version),
        "数据库版本 {version} 无法识别（当前支持到 {SCHEMA_VERSION}）"
    );
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    let tx = conn.transaction()?;
    if version == 0 {
        tx.execute_batch(CREATE_ITEMS)?;
    }
    tx.execute_batch(CREATE_TRANSLATIONS)?;
    tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
    tx.commit()?;
    Ok(())
}

fn remove_file_quietly(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => log::warn!("remove {path:?} failed: {err}"),
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pastelingo-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn memory_db() -> Db {
        Db::with_connection(Connection::open_in_memory().unwrap(), temp_dir(), None).unwrap()
    }

    fn text(content: &str) -> NewItem {
        NewItem::text(content.to_owned(), None, None, format!("h:{content}"))
    }

    fn with_sub(content: &str, sub_kind: &'static str) -> NewItem {
        NewItem::text(
            content.to_owned(),
            Some(sub_kind),
            None,
            format!("h:{content}"),
        )
    }

    fn image(db: &Db, name: &str, with_thumb: bool) -> NewItem {
        std::fs::write(db.images_dir().join(format!("{name}.png")), b"png").unwrap();
        let thumb = with_thumb.then(|| {
            let thumb = format!("{name}.thumb.png");
            std::fs::write(db.images_dir().join(&thumb), b"t").unwrap();
            thumb
        });
        NewItem::image(
            format!("{name}.png"),
            thumb,
            (1, 1),
            4,
            format!("image:{name}"),
        )
    }

    fn previews(items: Vec<ItemView>) -> Vec<String> {
        items.into_iter().map(|i| i.preview).collect()
    }

    fn all(db: &Db) -> Vec<String> {
        previews(db.list(0, Filter::All, None, None, 1000).unwrap())
    }

    #[test]
    fn duplicate_moves_to_front_without_new_row() {
        let db = memory_db();
        db.upsert_at(&text("a"), 10, 1).unwrap();
        db.upsert_at(&text("b"), 10, 2).unwrap();
        db.upsert_at(&text("a"), 10, 3).unwrap();

        assert_eq!(all(&db), ["a", "b"]);
    }

    #[test]
    fn evicts_least_recent_beyond_limit() {
        let db = memory_db();
        for (t, s) in ["1", "2", "3", "4"].into_iter().enumerate() {
            db.upsert_at(&text(s), 3, t as i64).unwrap();
        }

        assert_eq!(all(&db), ["4", "3", "2"]);
    }

    #[test]
    fn delete_removes_row_and_image_files() {
        let db = memory_db();
        db.upsert_at(&image(&db, "abc", true), 10, 1).unwrap();
        let item = db.list(0, Filter::All, None, None, 10).unwrap().remove(0);
        assert!(item.image_path.unwrap().ends_with("abc.thumb.png"));

        db.delete(&item.id).unwrap();

        assert!(all(&db).is_empty());
        assert!(!db.images_dir().join("abc.png").exists());
        assert!(!db.images_dir().join("abc.thumb.png").exists());
    }

    #[test]
    fn preview_is_truncated_but_char_count_is_full() {
        let db = memory_db();
        db.upsert_at(&text(&"字".repeat(1000)), 10, 1).unwrap();
        let item = db.list(0, Filter::All, None, None, 10).unwrap().remove(0);

        assert_eq!(item.preview.chars().count(), PREVIEW_CHARS);
        assert_eq!(item.char_count, 1000);
    }

    #[test]
    fn cursor_pagination_has_no_gaps_even_with_equal_timestamps() {
        let db = memory_db();
        // 7 条里有 4 条时间戳相同：只按时间翻页会漏或重，必须靠 id 兜底
        for (s, t) in [
            ("a", 1),
            ("b", 2),
            ("c", 2),
            ("d", 2),
            ("e", 2),
            ("f", 3),
            ("g", 4),
        ] {
            db.upsert_at(&text(s), 100, t).unwrap();
        }

        let mut seen = Vec::new();
        let mut cursor: Option<Cursor> = None;
        loop {
            let page = db.list(0, Filter::All, None, cursor.as_ref(), 2).unwrap();
            let Some(last) = page.last() else { break };
            cursor = Some(Cursor {
                updated_at: last.updated_at,
                id: last.id.clone(),
            });
            seen.extend(previews(page));
        }

        assert_eq!(seen.len(), 7);
        assert_eq!(seen.first().map(String::as_str), Some("g"));
        assert_eq!(seen.last().map(String::as_str), Some("a"));
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 7);
    }

    #[test]
    fn period_and_filter_apply_to_list_and_counts() {
        let db = memory_db();
        db.upsert_at(&text("old note"), 100, 10).unwrap();
        db.upsert_at(&with_sub("https://a.com", "url"), 100, 20)
            .unwrap();
        db.upsert_at(&with_sub("#fff", "color"), 100, 30).unwrap();
        db.upsert_at(&with_sub("a@b.com", "email"), 100, 40)
            .unwrap();
        db.upsert_at(&image(&db, "img", false), 100, 50).unwrap();
        db.upsert_at(
            &NewItem::files(&["/a".into(), "/b".into()], "files:ab".into()),
            100,
            60,
        )
        .unwrap();

        let counts = db.counts(15, None).unwrap();
        assert_eq!(counts["all"], 5);
        assert_eq!(counts["text"], 1, "email 算文本，url / color 不算");
        assert_eq!(counts["url"], 1);
        assert_eq!(counts["color"], 1);
        assert_eq!(counts["image"], 1);
        assert_eq!(counts["files"], 1);

        assert_eq!(
            previews(db.list(15, Filter::Text, None, None, 10).unwrap()),
            ["a@b.com"]
        );
        assert_eq!(
            previews(db.list(0, Filter::Text, None, None, 10).unwrap()),
            ["a@b.com", "old note"]
        );
        assert_eq!(db.counts(1000, None).unwrap()["all"], 0);

        let files = db.list(0, Filter::Files, None, None, 10).unwrap().remove(0);
        assert_eq!(files.char_count, 2);
    }

    fn search(db: &Db, filter: Filter, query: &str) -> Vec<String> {
        let search = Search::parse(query);
        previews(db.list(0, filter, search.as_ref(), None, 100).unwrap())
    }

    #[test]
    fn search_needs_every_term_and_ignores_ascii_case() {
        let db = memory_db();
        db.upsert_at(&text("Hello World"), 100, 1).unwrap();
        db.upsert_at(&text("hello there"), 100, 2).unwrap();
        db.upsert_at(&text("世界和平"), 100, 3).unwrap();
        db.upsert_at(&with_sub("https://GitHub.com/rust", "url"), 100, 4)
            .unwrap();
        db.upsert_at(
            &NewItem::files(&["/Users/a/Report.pdf".into()], "files:r".into()),
            100,
            5,
        )
        .unwrap();
        db.upsert_at(&image(&db, "hello", false), 100, 6).unwrap();

        assert_eq!(
            search(&db, Filter::All, "HELLO"),
            ["hello there", "Hello World"],
            "图片的文件名里有 hello 也不算"
        );
        assert_eq!(
            search(&db, Filter::All, "  world   hello "),
            ["Hello World"]
        );
        assert_eq!(search(&db, Filter::All, "世界"), ["世界和平"]);
        assert_eq!(
            search(&db, Filter::All, "github"),
            ["https://GitHub.com/rust"]
        );
        assert_eq!(search(&db, Filter::All, "report"), ["/Users/a/Report.pdf"]);
        assert_eq!(search(&db, Filter::Text, "github"), Vec::<String>::new());
        assert!(Search::parse(" \t\n").is_none());

        let counts = db.counts(0, Search::parse("o").as_ref()).unwrap();
        assert_eq!(counts["all"], 4);
        assert_eq!(counts["text"], 2);
        assert_eq!(counts["url"], 1);
        assert_eq!(counts["files"], 1);
        assert_eq!(counts["image"], 0);
    }

    #[test]
    fn search_treats_like_wildcards_literally() {
        let db = memory_db();
        for s in ["100%", "1000", "a_b", "axb", r"C:\dir", "C:dir"] {
            db.upsert_at(&text(s), 100, 1).unwrap();
        }

        assert_eq!(search(&db, Filter::All, "0%"), ["100%"]);
        assert_eq!(search(&db, Filter::All, "a_b"), ["a_b"]);
        assert_eq!(search(&db, Filter::All, r":\d"), [r"C:\dir"]);
    }

    #[test]
    fn search_respects_since_and_pages_with_cursor() {
        let db = memory_db();
        for t in 1..=5 {
            db.upsert_at(&text(&format!("note {t}")), 100, t).unwrap();
        }
        db.upsert_at(&text("other"), 100, 6).unwrap();
        let s = Search::parse("note");

        let first = db.list(0, Filter::All, s.as_ref(), None, 2).unwrap();
        let last = first.last().unwrap();
        let cursor = Cursor {
            updated_at: last.updated_at,
            id: last.id.clone(),
        };
        let second = db
            .list(0, Filter::All, s.as_ref(), Some(&cursor), 10)
            .unwrap();
        assert_eq!(previews(first), ["note 5", "note 4"]);
        assert_eq!(previews(second), ["note 3", "note 2", "note 1"]);

        assert_eq!(
            previews(db.list(4, Filter::All, s.as_ref(), None, 10).unwrap()),
            ["note 5", "note 4"]
        );
        assert_eq!(db.counts(4, s.as_ref()).unwrap()["all"], 2);
    }

    #[test]
    fn search_preview_jumps_to_late_match() {
        let db = memory_db();
        let early = format!("needle 在开头{}", "。".repeat(1000));
        let late_lines = format!("{}第七行有 Needle 和后文", "一行\n".repeat(7));
        let late_long = format!("{}needle 在很后面", "字".repeat(2000));
        for s in [&early, &late_lines, &late_long] {
            db.upsert_at(&text(s), 100, 1).unwrap();
        }
        let long_url = format!("https://a.com/?q={}&needle=1", "x".repeat(300));
        db.upsert_at(&with_sub(&long_url, "url"), 100, 1).unwrap();
        let find = |prefix: &str| {
            search(&db, Filter::All, "NEEDLE")
                .into_iter()
                .find(|p| p.contains(prefix))
                .unwrap()
        };

        let p = find("在开头");
        assert!(p.starts_with("needle"), "命中在前面，预览不变");
        assert_eq!(p.chars().count(), PREVIEW_CHARS);

        assert_eq!(
            find("第七行"),
            "…第七行有 Needle 和后文",
            "从命中所在行开始"
        );

        let p = find("很后面");
        assert_eq!(
            p,
            format!("…{}needle 在很后面", "字".repeat(SNIPPET_LEAD)),
            "同一行里往前最多带 SNIPPET_LEAD 个字"
        );

        assert!(
            find("a.com").starts_with("https://"),
            "链接不截，卡片要解析域名"
        );

        let plain = previews(db.list(0, Filter::All, None, None, 10).unwrap());
        assert!(
            plain.iter().all(|p| !p.starts_with('…')),
            "不搜索时预览不变"
        );
    }

    #[test]
    fn delete_before_removes_old_rows_and_their_images() {
        let db = memory_db();
        db.upsert_at(&image(&db, "old", true), 100, 10).unwrap();
        db.upsert_at(&text("old"), 100, 20).unwrap();
        db.upsert_at(&text("new"), 100, 30).unwrap();

        assert_eq!(db.stats_before(25).unwrap(), (2, 4 + 3));
        assert_eq!(db.delete_before(25).unwrap(), 2);

        assert_eq!(all(&db), ["new"]);
        assert!(!db.images_dir().join("old.png").exists());
        assert!(!db.images_dir().join("old.thumb.png").exists());

        assert_eq!(db.delete_before(i64::MAX).unwrap(), 1);
        assert!(all(&db).is_empty());
    }

    #[test]
    fn usage_counts_rows_and_image_bytes() {
        let db = memory_db();
        db.upsert_at(&text("hello"), 100, 1).unwrap();
        db.upsert_at(&image(&db, "x", false), 100, 2).unwrap();

        assert_eq!(db.usage().unwrap(), Usage { count: 2, bytes: 4 });
    }

    #[test]
    fn hot_queries_only_touch_the_index() {
        let db = memory_db();
        let conn = db.conn();
        let plan = |sql: &str| -> String {
            conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
                .join(" | ")
        };

        let count_plan = plan(&format!(
            "SELECT ifnull(sum({}), 0) FROM items WHERE updated_at >= 0",
            Filter::Text.condition()
        ));
        assert!(
            count_plan.contains("COVERING INDEX idx_items_recent"),
            "{count_plan}"
        );

        let page_plan = plan(
            "SELECT id FROM items WHERE updated_at >= 0 AND (updated_at, id) < (5, 'x')
             ORDER BY updated_at DESC, id DESC LIMIT 60",
        );
        assert!(page_plan.contains("idx_items_recent"), "{page_plan}");
        assert!(
            !page_plan.contains("TEMP B-TREE"),
            "不应额外排序: {page_plan}"
        );

        // 搜索时仍按索引顺序走，凑够一页就停，不会把命中的行全取出来再排序
        let search_plan = plan(&format!(
            "SELECT id FROM items WHERE updated_at >= 0 AND {}
             ORDER BY updated_at DESC, id DESC LIMIT 60",
            Search::parse("a b")
                .unwrap()
                .condition()
                .replace('?', "'%a%'")
        ));
        assert!(search_plan.contains("idx_items_recent"), "{search_plan}");
        assert!(
            !search_plan.contains("TEMP B-TREE"),
            "不应额外排序: {search_plan}"
        );

        let usage_plan = plan("SELECT count(*), sum(bytes) FROM items WHERE kind = 'image'");
        assert!(usage_plan.contains("COVERING INDEX"), "{usage_plan}");
    }

    #[test]
    fn opens_minipaste_v2_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(CREATE_ITEMS).unwrap();
        conn.execute_batch(
            "INSERT INTO items (id, kind, hash, created_at, updated_at, preview, content)
             VALUES ('x', 'text', 'h', 1, 1, 'old', 'old'); PRAGMA user_version = 2;",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let db = Db::with_connection(conn, temp_dir(), None).unwrap();
        assert_eq!(all(&db), ["old"]);
        db.save_translation("x", "en", "fake", "OLD").unwrap();
    }

    #[test]
    fn rejects_unknown_schema_version() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
        assert!(migrate(&mut conn).is_err());
    }

    #[test]
    fn upsert_returns_stable_id_and_keeps_translation() {
        let db = memory_db();
        let id = db.upsert_at(&text("hello"), 10, 1).unwrap();
        db.save_translation(&id, "zh-Hans", "a", "你好").unwrap();
        assert_eq!(db.upsert_at(&text("hello"), 10, 2).unwrap(), id);
        db.save_translation(&id, "zh-Hans", "b", "您好").unwrap();
        assert_eq!(
            db.translation(&id, "zh-Hans").unwrap(),
            Some(("b".to_owned(), "您好".to_owned()))
        );
        assert_eq!(db.translation(&id, "en").unwrap(), None);
        assert!(db.list(0, Filter::All, None, None, 1).unwrap()[0].translated);
    }

    #[test]
    fn deleting_item_removes_translation_and_late_save_is_ignored() {
        let db = memory_db();
        let id = db.upsert_at(&text("hello"), 10, 1).unwrap();
        db.save_translation(&id, "zh-Hans", "a", "你好").unwrap();
        db.delete(&id).unwrap();
        assert_eq!(db.translation(&id, "zh-Hans").unwrap(), None);
        // 翻译途中记录被删：晚到的译文不报错，也不留下孤儿
        db.save_translation(&id, "zh-Hans", "a", "你好").unwrap();
        assert_eq!(db.translation(&id, "zh-Hans").unwrap(), None);
    }

    #[test]
    fn search_covers_translations() {
        let db = memory_db();
        let id = db.upsert_at(&text("hello world"), 10, 1).unwrap();
        db.save_translation(&id, "zh-Hans", "a", "你好，世界")
            .unwrap();
        db.upsert_at(&text("other"), 10, 2).unwrap();
        assert_eq!(search(&db, Filter::All, "世界"), ["你好，世界"]);
        assert_eq!(search(&db, Filter::All, "world 世界"), ["hello world"]);
        assert_eq!(
            db.counts(0, Search::parse("世界").as_ref()).unwrap()["all"],
            1
        );
    }
}
