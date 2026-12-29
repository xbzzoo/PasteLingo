//! 翻译记录。自带原文和译文，每个翻译服务各存一份译文，与剪贴板记录（`items` 表）互不引用：
//! 同一段文字两边各存一份，任何一边增删、粘贴都不影响另一边。

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::Serialize;

use super::{now_ms, preview_of, Cursor, Db, Search};
use crate::core::digest;

pub(super) const CREATE: &str = "
CREATE TABLE translations (
    id         TEXT    PRIMARY KEY,
    hash       TEXT    NOT NULL,            -- 原文的哈希，与 target 一起去重
    target     TEXT    NOT NULL,            -- 目标语言，见 core::language::Lang
    original   TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,            -- 最近一次翻译或粘贴，列表按它倒序
    UNIQUE (hash, target)
);
CREATE INDEX idx_translations_recent ON translations (updated_at, id);
";

pub(super) const CREATE_RESULTS: &str = "
CREATE TABLE translation_results (
    translation_id TEXT    NOT NULL REFERENCES translations(id) ON DELETE CASCADE,
    engine         TEXT    NOT NULL,        -- 翻译引擎 id，同一个引擎只留最新的译文
    source         TEXT    NOT NULL,        -- 引擎和模型，见 Translator::source
    position       INTEGER NOT NULL,        -- 显示顺序，最小的是主要译文
    text           TEXT    NOT NULL,
    PRIMARY KEY (translation_id, engine)
) WITHOUT ROWID;
";

/// v4 的一条记录只有一份译文，就在记录自己身上。
pub(super) const UPGRADE_FROM_V4: &str = "
INSERT INTO translation_results (translation_id, engine, source, position, text)
SELECT id, CASE instr(engine, ':') WHEN 0 THEN engine ELSE substr(engine, 1, instr(engine, ':') - 1) END,
       engine, 0, translated
FROM translations WHERE engine IS NOT NULL AND translated IS NOT NULL;
ALTER TABLE translations DROP COLUMN engine;
ALTER TABLE translations DROP COLUMN translated;
";

/// v3 的译文挂在剪贴板记录上，这里搬成独立记录。
///
/// v3 里截图翻译、输入翻译的原文也写进了 `items`。它们一存好就开始翻译，几秒内必有译文，
/// 之后又没再用过，据此认出来，只留在翻译里；拿不准的两边都留。
pub(super) const UPGRADE_FROM_V3: &str = "
INSERT INTO translations (id, hash, target, original, created_at, updated_at)
SELECT lower(hex(randomblob(16))), i.hash, t.target, i.content, t.created_at, t.created_at
FROM translations_v3 t JOIN items i ON i.id = t.item_id;
INSERT INTO translation_results (translation_id, engine, source, position, text)
SELECT n.id, CASE instr(t.engine, ':') WHEN 0 THEN t.engine ELSE substr(t.engine, 1, instr(t.engine, ':') - 1) END,
       t.engine, 0, t.text
FROM translations_v3 t JOIN items i ON i.id = t.item_id
JOIN translations n ON n.hash = i.hash AND n.target = t.target;
DELETE FROM items WHERE kind = 'text' AND updated_at = created_at AND EXISTS (
    SELECT 1 FROM translations_v3 t
    WHERE t.item_id = items.id AND t.created_at - items.created_at < 10000);
DROP TABLE translations_v3;
";

const SEARCH_COLUMNS: &[&str] = &[
    "original",
    "(SELECT ifnull(group_concat(text, char(10)), '')
      FROM translation_results WHERE translation_id = translations.id)",
];

/// 主要译文：面板上显示、粘贴时用的那份。
const MAIN_RESULT: &str = "(SELECT text FROM translation_results
    WHERE translation_id = translations.id ORDER BY position LIMIT 1)";

/// 返回给前端的列表项。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslationView {
    pub id: String,
    /// 目标语言标识。
    pub target: String,
    /// 原文、译文的开头；搜索时可能换成命中处附近的一段。
    pub original: String,
    /// 主要译文，还没翻成时为 null。
    pub translated: Option<String>,
    /// 一共有几份译文。
    pub results: i64,
    /// 原文字符数。
    pub char_count: i64,
    pub updated_at: i64,
}

pub struct StoredTranslation {
    pub target: String,
    pub original: String,
    pub translated: Option<String>,
}

/// 开始翻译时登记的结果。
pub struct Recorded {
    pub id: String,
    /// 以前翻过的，按显示顺序。
    pub saved: Vec<Saved>,
}

/// 一个引擎给出的译文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub engine: String,
    /// 引擎和模型，见 `Translator::source`。
    pub source: String,
    pub text: String,
}

impl Db {
    /// 登记一次翻译，翻译失败时原文也不会丢。同一段原文再翻只顶到最前；
    /// 超过 `max` 条时淘汰最久未用的。
    pub fn record_translation(
        &self,
        original: &str,
        target: &str,
        max: usize,
    ) -> anyhow::Result<Recorded> {
        self.record_translation_at(original, target, max, now_ms())
    }

    fn record_translation_at(
        &self,
        original: &str,
        target: &str,
        max: usize,
        now: i64,
    ) -> anyhow::Result<Recorded> {
        let conn = self.conn();
        let id: String = conn.query_row(
            "INSERT INTO translations (id, hash, target, original, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(hash, target) DO UPDATE SET updated_at = excluded.updated_at
             RETURNING id",
            params![
                uuid::Uuid::new_v4().to_string(),
                digest::content("text", original.as_bytes()),
                target,
                original,
                now
            ],
            |r| r.get(0),
        )?;
        let saved = conn
            .prepare_cached(
                "SELECT engine, source, text FROM translation_results
                 WHERE translation_id = ?1 ORDER BY position",
            )?
            .query_map([&id], |r| {
                Ok(Saved {
                    engine: r.get(0)?,
                    source: r.get(1)?,
                    text: r.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        conn.execute(
            "DELETE FROM translations WHERE id IN (
                SELECT id FROM translations ORDER BY updated_at DESC, id DESC LIMIT -1 OFFSET ?1)",
            [max as i64],
        )?;
        Ok(Recorded { id, saved })
    }

    /// 存下一个引擎的译文，它以前的译文会被覆盖。记录已被删除时什么也不做。
    pub fn finish_translation(
        &self,
        id: &str,
        position: usize,
        result: &Saved,
    ) -> anyhow::Result<()> {
        self.conn().execute(
            "INSERT INTO translation_results (translation_id, engine, source, position, text)
             SELECT id, ?2, ?3, ?4, ?5 FROM translations WHERE id = ?1
             ON CONFLICT(translation_id, engine) DO UPDATE SET
                 source = excluded.source, position = excluded.position, text = excluded.text",
            params![
                id,
                result.engine,
                result.source,
                position as i64,
                result.text
            ],
        )?;
        Ok(())
    }

    pub fn translation(&self, id: &str) -> anyhow::Result<Option<StoredTranslation>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT original, {MAIN_RESULT}, target FROM translations WHERE id = ?1"),
                [id],
                |r| {
                    Ok(StoredTranslation {
                        original: r.get(0)?,
                        translated: r.get(1)?,
                        target: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// 粘贴后把记录顶到最前。
    pub fn touch_translation(&self, id: &str) -> anyhow::Result<()> {
        self.conn().execute(
            "UPDATE translations SET updated_at = ?1 WHERE id = ?2",
            params![now_ms(), id],
        )?;
        Ok(())
    }

    pub fn delete_translation(&self, id: &str) -> anyhow::Result<()> {
        self.conn()
            .execute("DELETE FROM translations WHERE id = ?1", [id])?;
        Ok(())
    }

    /// 一页翻译记录，参数含义同 [`Db::list`]。搜索时原文、译文里出现都算命中。
    pub fn list_translations(
        &self,
        since: i64,
        search: Option<&Search>,
        after: Option<&Cursor>,
        limit: u32,
    ) -> anyhow::Result<Vec<TranslationView>> {
        let mut sql = format!(
            "SELECT id, original, {MAIN_RESULT}, updated_at, target,
                    (SELECT count(*) FROM translation_results WHERE translation_id = translations.id)
             FROM translations WHERE updated_at >= ?"
        );
        let mut args = vec![Value::from(since)];
        if let Some(search) = search {
            search.append_to(&mut sql, &mut args, SEARCH_COLUMNS);
        }
        if let Some(c) = after {
            sql.push_str(" AND (updated_at, id) < (?, ?)");
            args.extend([Value::from(c.updated_at), Value::from(c.id.clone())]);
        }
        sql.push_str(" ORDER BY updated_at DESC, id DESC LIMIT ?");
        args.push(Value::from(limit));

        let preview = |text: &str| {
            search
                .and_then(|s| s.snippet(text))
                .unwrap_or_else(|| preview_of(text))
        };
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(args), |r| {
                let original: String = r.get(1)?;
                let translated: Option<String> = r.get(2)?;
                Ok(TranslationView {
                    id: r.get(0)?,
                    target: r.get(4)?,
                    char_count: original.chars().count() as i64,
                    original: preview(&original),
                    translated: translated.as_deref().map(preview),
                    results: r.get(5)?,
                    updated_at: r.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// `since` 之后（命中 `search` 的）翻译记录条数。
    pub fn count_translations(&self, since: i64, search: Option<&Search>) -> anyhow::Result<i64> {
        let mut sql = String::from("SELECT count(*) FROM translations WHERE updated_at >= ?");
        let mut args = vec![Value::from(since)];
        if let Some(search) = search {
            search.append_to(&mut sql, &mut args, SEARCH_COLUMNS);
        }
        Ok(self
            .conn()
            .prepare_cached(&sql)?
            .query_row(params_from_iter(args), |r| r.get(0))?)
    }
}

/// `before` 之前的条数和大约占用的字节数。
pub(super) fn stats_before(conn: &Connection, before: i64) -> rusqlite::Result<(i64, i64)> {
    conn.query_row(
        "SELECT count(*),
                ifnull(sum(length(CAST(original AS BLOB))
                           + (SELECT ifnull(sum(length(CAST(text AS BLOB))), 0)
                              FROM translation_results WHERE translation_id = translations.id)), 0)
         FROM translations WHERE updated_at < ?1",
        [before],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

#[cfg(test)]
mod tests {
    use super::super::tests::{all, memory_db, text};
    use super::*;

    fn finish(db: &Db, id: &str, engine: &str, text: &str) {
        db.finish_translation(id, 0, &saved(engine, text)).unwrap();
    }

    fn saved(engine: &str, text: &str) -> Saved {
        Saved {
            engine: engine.to_owned(),
            source: engine.to_owned(),
            text: text.to_owned(),
        }
    }

    fn originals(db: &Db, query: &str) -> Vec<String> {
        let search = Search::parse(query);
        db.list_translations(0, search.as_ref(), None, 100)
            .unwrap()
            .into_iter()
            .map(|t| t.original)
            .collect()
    }

    #[test]
    fn clipboard_and_translations_never_affect_each_other() {
        let db = memory_db();
        let copied = db.upsert_at(&text("hello"), 10, 1).unwrap();
        let done = db.record_translation_at("hello", "zh-Hans", 10, 2).unwrap();
        finish(&db, &done.id, "a", "你好");
        db.record_translation_at("only here", "zh-Hans", 10, 3)
            .unwrap();
        assert_eq!(all(&db), ["hello"], "翻译不进剪贴板");

        // 删剪贴板那份，翻译还在
        db.delete(&copied).unwrap();
        assert_eq!(originals(&db, ""), ["only here", "hello"]);

        // 反过来也一样；再复制也不会让翻译回来
        db.upsert_at(&text("hello"), 10, 4).unwrap();
        db.delete_translation(&done.id).unwrap();
        assert_eq!(all(&db), ["hello"]);
        assert_eq!(originals(&db, ""), ["only here"]);

        // 上限也各算各的
        for i in 0..5 {
            db.upsert_at(&text(&i.to_string()), 2, 10 + i).unwrap();
        }
        assert_eq!(originals(&db, ""), ["only here"]);
    }

    #[test]
    fn same_original_is_reused_and_moves_to_front() {
        let db = memory_db();
        let first = db.record_translation_at("a", "en", 10, 1).unwrap();
        assert!(first.saved.is_empty());
        finish(&db, &first.id, "x", "A");
        db.record_translation_at("b", "en", 10, 2).unwrap();

        let again = db.record_translation_at("a", "en", 10, 3).unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(again.saved, [saved("x", "A")]);
        assert_eq!(originals(&db, ""), ["a", "b"]);

        db.record_translation_at("c", "en", 2, 4).unwrap();
        assert_eq!(originals(&db, ""), ["c", "a"], "超过上限淘汰最久未用的");
    }

    #[test]
    fn each_target_language_has_its_own_record() {
        let db = memory_db();
        let ja = db.record_translation_at("a", "ja", 10, 1).unwrap().id;
        finish(&db, &ja, "x", "あ");
        let ko = db.record_translation_at("a", "ko", 10, 2).unwrap();
        assert!(ko.saved.is_empty(), "不会拿日语译文当韩语");
        assert_eq!(originals(&db, "").len(), 2);
        assert_eq!(db.translation(&ja).unwrap().unwrap().target, "ja");
    }

    #[test]
    fn keeps_one_result_per_engine() {
        let db = memory_db();
        let id = db.record_translation_at("a", "en", 10, 1).unwrap().id;
        db.finish_translation(&id, 2, &saved("glm", "slow"))
            .unwrap();
        db.finish_translation(&id, 0, &saved("microsoft", "fast"))
            .unwrap();
        db.finish_translation(&id, 2, &saved("glm", "better"))
            .unwrap();

        let again = db.record_translation_at("a", "en", 10, 2).unwrap();
        assert_eq!(
            again.saved,
            [saved("microsoft", "fast"), saved("glm", "better")],
            "按显示顺序，与谁先返回无关"
        );
        let listed = db.list_translations(0, None, None, 10).unwrap();
        assert_eq!(listed[0].translated.as_deref(), Some("fast"));
        assert_eq!(listed[0].results, 2);
        assert_eq!(originals(&db, "better"), ["a"], "每份译文都能搜到");
        assert_eq!(stats_before(&db.conn(), 9).unwrap(), (1, 11));

        db.delete_translation(&id).unwrap();
        let left: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM translation_results", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0, "译文跟着记录一起删");
    }

    #[test]
    fn late_result_for_deleted_record_is_ignored() {
        let db = memory_db();
        let id = db.record_translation("a", "en", 10).unwrap().id;
        db.delete_translation(&id).unwrap();
        finish(&db, &id, "x", "A");
        assert!(db.translation(&id).unwrap().is_none());
    }

    #[test]
    fn search_covers_both_languages_and_pages() {
        let db = memory_db();
        for (t, original, translated) in [
            (1, "hello world", Some("你好，世界")),
            (2, "world peace", None),
            (3, "other", Some("其他")),
        ] {
            let id = db
                .record_translation_at(original, "zh-Hans", 10, t)
                .unwrap()
                .id;
            if let Some(translated) = translated {
                finish(&db, &id, "a", translated);
            }
        }
        assert_eq!(originals(&db, "世界"), ["hello world"]);
        assert_eq!(originals(&db, "world 世界"), ["hello world"]);
        assert_eq!(originals(&db, "WORLD"), ["world peace", "hello world"]);
        let s = Search::parse("world");
        assert_eq!(db.count_translations(0, s.as_ref()).unwrap(), 2);
        assert_eq!(db.count_translations(2, None).unwrap(), 2);

        let first = db.list_translations(0, None, None, 2).unwrap();
        assert_eq!(first[1].translated, None);
        let cursor = Cursor {
            updated_at: first[1].updated_at,
            id: first[1].id.clone(),
        };
        let rest = db.list_translations(0, None, Some(&cursor), 10).unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].original, "hello world");
    }
}
