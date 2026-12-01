//! 工作线程里的标注改动：加去标签、星级、备注、标签改名与删除、标签计数、快照撤销（设计 7.4、第 9 节）。

use super::follow;
use super::model::{
    Items, LibraryId, MAX_NOTE_CHARS, Record, add_tags, is_under, normalize_tag, remove_tags,
    tag_key,
};
use super::state::{Worker, diff_keys, now_ms};
use super::types::*;
use crate::catalog::registry::FileId;
use std::collections::{BTreeMap, BTreeSet};

/// 预处理过的改动。
enum Op {
    Tags {
        add: Vec<String>,
        remove: Vec<String>,
    },
    Rating(Option<u8>),
    Note(Option<String>),
}

fn prepare(op: &EditOp) -> Option<Op> {
    Some(match op {
        EditOp::Tags { add, remove } => Op::Tags {
            add: add.iter().filter_map(|t| normalize_tag(t)).collect(),
            remove: remove
                .iter()
                .filter_map(|t| normalize_tag(t))
                .map(|t| tag_key(&t))
                .collect(),
        },
        EditOp::Rating(r) => match r {
            Some(v) if !(1..=5).contains(v) => return None,
            r => Op::Rating(*r),
        },
        EditOp::Note(n) => {
            let t: String = n.trim().chars().take(MAX_NOTE_CHARS).collect();
            Op::Note((!t.is_empty()).then_some(t))
        }
    })
}

/// 对一条记录做改动；内容没变返回 `None`。
fn edited(cur: Option<&Record>, op: &Op, now: i64) -> Option<Record> {
    let old = cur
        .filter(|r| r.gone.is_none())
        .cloned()
        .unwrap_or_default();
    let mut new = old.clone();
    match op {
        Op::Tags { add, remove } => {
            remove_tags(&mut new, remove);
            add_tags(&mut new, add);
        }
        Op::Rating(r) => new.rating = *r,
        Op::Note(n) => new.note = n.clone(),
    }
    if new == old {
        return None;
    }
    Some(finish(new, now))
}

/// 改动后的记录：更新 `t`；内容全空时变成只有 `t` 的清除记录。
fn finish(mut rec: Record, now: i64) -> Record {
    if !rec.has_content() {
        return Record {
            t: now,
            ..Default::default()
        };
    }
    rec.t = now;
    rec
}

/// 改名后的一个标签：`from_segs` 段以内是前缀，换成 `to`，其余段接在后面。
fn renamed_tag(tag: &str, from_segs: usize, to: &str) -> Option<String> {
    let rest: Vec<&str> = tag.split('/').skip(from_segs).collect();
    if rest.is_empty() {
        Some(to.to_string())
    } else {
        normalize_tag(&format!("{to}/{}", rest.join("/")))
    }
}

impl Worker {
    /// 改动前克隆涉及的库，改动后按差异记快照。
    fn snapshot_of(&self, before: &[(usize, Items)]) -> Vec<(LibraryId, String, Option<Record>)> {
        let mut out = Vec::new();
        for (i, items) in before {
            let id = self.libs[*i].id;
            for (_, k) in diff_keys(id, items, &self.libs[*i].items) {
                out.push((id, k.clone(), items.get(&k).cloned()));
            }
        }
        out
    }

    #[cfg(test)]
    pub fn edit(&mut self, ids: &[FileId], op: &EditOp) -> EditResult {
        self.edit_into(ids, op, None)
    }

    /// 同 `edit`；`into` 是仍在的、不含移除素材库的快照时，把这次的旧值并进它（已有的键保留
    /// 第一次的旧值），并把它挪到最新，返回它的号；否则另记一份快照。
    pub fn edit_into(&mut self, ids: &[FileId], op: &EditOp, into: Option<u64>) -> EditResult {
        let mut res = EditResult::default();
        let Some(op) = prepare(op) else {
            return res;
        };
        let mut targets: Vec<(usize, String)> = Vec::new();
        for id in ids {
            let located = self
                .registry
                .path(*id)
                .and_then(|p| follow::locate(&self.libs, &p));
            match located {
                Some((i, k)) if self.is_ready(i) => targets.push((i, k)),
                Some((i, _)) if self.is_read_only(i) => res.read_only += 1,
                _ => res.not_in_library += 1,
            }
        }
        let involved: BTreeSet<usize> = targets.iter().map(|(i, _)| *i).collect();
        let before: Vec<(usize, Items)> = involved
            .iter()
            .map(|i| (*i, self.libs[*i].items.clone()))
            .collect();
        let now = now_ms();
        for (i, key) in &targets {
            res.done += 1;
            let Some(rec) = edited(self.libs[*i].items.get(key), &op, now) else {
                continue;
            };
            // 这个键上若是等着认回的离开项，先改存到别名键，别被覆盖。
            let mut aside = Vec::new();
            follow::preserve_gone(&mut self.libs, *i, key, &mut aside);
            self.libs[*i].items.insert(key.clone(), rec);
        }
        let records = self.snapshot_of(&before);
        if records.is_empty() {
            return res;
        }
        let keys: Vec<(LibraryId, String)> =
            records.iter().map(|(l, k, _)| (*l, k.clone())).collect();
        res.snapshot = Some(
            match into.and_then(|n| self.merge_snap(n, records.clone())) {
                Some(n) => n,
                None => self.push_snap(records, None),
            },
        );
        self.touched(&keys, matches!(op, Op::Tags { .. }));
        res
    }

    /// 改动全部可写库里的标签；`rewrite` 返回新的标签表，`None` 表示这条不改。
    fn rewrite_tags(&mut self, rewrite: &dyn Fn(&[String]) -> Option<Vec<String>>) -> TagOpResult {
        let mut res = TagOpResult {
            skipped: self.skipped_names(),
            ..Default::default()
        };
        let now = now_ms();
        let mut before = Vec::new();
        for i in 0..self.libs.len() {
            if !self.is_ready(i) {
                continue;
            }
            let mut changed: Vec<(String, Record)> = Vec::new();
            for (k, r) in &self.libs[i].items {
                if !r.is_live() {
                    continue;
                }
                if let Some(tags) = rewrite(&r.tags)
                    && tags != r.tags
                {
                    let rec = Record { tags, ..r.clone() };
                    changed.push((k.clone(), finish(rec, now)));
                }
            }
            if changed.is_empty() {
                continue;
            }
            before.push((i, self.libs[i].items.clone()));
            res.done += changed.len() as u32;
            for (k, r) in changed {
                self.libs[i].items.insert(k, r);
            }
        }
        let records = self.snapshot_of(&before);
        if records.is_empty() {
            return res;
        }
        let keys: Vec<(LibraryId, String)> =
            records.iter().map(|(l, k, _)| (*l, k.clone())).collect();
        res.snapshot = Some(self.push_snap(records, None));
        self.touched(&keys, true);
        res
    }

    /// 改名：`to` 已存在等同合并（沿用已有写法），子标签一起换前缀。
    pub fn tag_rename(&mut self, from: &str, to: &str) -> TagOpResult {
        let (Some(from), Some(to)) = (normalize_tag(from), normalize_tag(to)) else {
            return TagOpResult::default();
        };
        let from_key = tag_key(&from);
        let to_key = tag_key(&to);
        // 目标已有的写法（只看不受这次改名影响的标签）。
        let existing = (from_key != to_key)
            .then(|| {
                self.libs
                    .iter()
                    .flat_map(|l| l.items.values())
                    .filter(|r| r.is_live())
                    .flat_map(|r| r.tags.iter())
                    .find(|t| tag_key(t) == to_key)
                    .cloned()
            })
            .flatten();
        let to = existing.unwrap_or(to);
        let from_segs = from.split('/').count();
        self.rewrite_tags(&|tags| {
            if !tags.iter().any(|t| is_under(&tag_key(t), &from_key)) {
                return None;
            }
            let mut out: Vec<String> = Vec::new();
            for t in tags {
                let new = if is_under(&tag_key(t), &from_key) {
                    renamed_tag(t, from_segs, &to).unwrap_or_else(|| t.clone())
                } else {
                    t.clone()
                };
                let k = tag_key(&new);
                if !out.iter().any(|e| tag_key(e) == k) {
                    out.push(new);
                }
            }
            Some(out)
        })
    }

    /// 从全部图上去掉这个标签与它的子标签。
    pub fn tag_delete(&mut self, name: &str) -> TagOpResult {
        let Some(name) = normalize_tag(name) else {
            return TagOpResult::default();
        };
        let key = tag_key(&name);
        self.rewrite_tags(&|tags| {
            let kept: Vec<String> = tags
                .iter()
                .filter(|t| !is_under(&tag_key(t), &key))
                .cloned()
                .collect();
            (kept.len() != tags.len()).then_some(kept)
        })
    }

    /// 标签计数：父标签计数含子标签（每张图只算一次），按层级顺序排列。
    pub fn tags(&self, lib: Option<LibraryId>) -> Vec<TagInfo> {
        // 比较键的各段 → (显示写法, 张数)
        let mut acc: BTreeMap<Vec<String>, (String, u32)> = BTreeMap::new();
        for (i, l) in self.libs.iter().enumerate() {
            if lib.is_some_and(|id| id != l.id) || !self.readable(i) {
                continue;
            }
            for r in l.items.values().filter(|r| r.is_live()) {
                let mut seen: BTreeSet<Vec<String>> = BTreeSet::new();
                for t in &r.tags {
                    let segs: Vec<&str> = t.split('/').collect();
                    for n in 1..=segs.len() {
                        let name = segs[..n].join("/");
                        let key: Vec<String> = name.split('/').map(tag_key).collect();
                        if seen.insert(key.clone()) {
                            let e = acc.entry(key).or_insert((name, 0));
                            e.1 += 1;
                        }
                    }
                }
            }
        }
        acc.into_iter()
            .map(|(k, (name, count))| TagInfo {
                name,
                count,
                depth: k.len() as u32 - 1,
            })
            .collect()
    }

    /// 把 `records` 并进快照 `n`（快照里已有的键不动），并挪到最新；快照不在或含移除素材库时 `None`。
    fn merge_snap(
        &mut self,
        n: u64,
        records: Vec<(LibraryId, String, Option<Record>)>,
    ) -> Option<u64> {
        let pos = self
            .snaps
            .iter()
            .position(|s| s.n == n && s.removed.is_none())?;
        let mut snap = self.snaps.remove(pos)?;
        for (id, key, old) in records {
            if !snap.records.iter().any(|(l, k, _)| *l == id && *k == key) {
                snap.records.push((id, key, old));
            }
        }
        self.snaps.push_back(snap);
        Some(n)
    }

    /// 原样写回快照里的键（`t` 取现在）；快照已不在、或一个键也还原不了时返回 `Err(())`。
    pub fn undo_annot(&mut self, n: u64) -> Result<usize, ()> {
        let snap = self.snaps.iter().find(|s| s.n == n).ok_or(())?;
        let records = snap.records.clone();
        let wanted = records.len();
        let now = now_ms();
        let mut keys = Vec::new();
        for (id, key, old) in records {
            let Some(i) = self.idx(id) else { continue };
            if !self.is_ready(i) {
                continue;
            }
            let rec = match old {
                Some(mut r) => {
                    r.t = now;
                    r
                }
                None => Record {
                    t: now,
                    ..Default::default()
                },
            };
            self.libs[i].items.insert(key.clone(), rec);
            keys.push((id, key));
        }
        let count = keys.len();
        // 快照里有键却一个也还原不了（库离线、只读或已移除）：算失败，别让撤销看起来成功了。
        if wanted > 0 && count == 0 {
            return Err(());
        }
        self.touched(&keys, true);
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renamed_tag_replaces_prefix_segments() {
        assert_eq!(renamed_tag("角色", 1, "人物").as_deref(), Some("人物"));
        assert_eq!(
            renamed_tag("角色/女性", 1, "人物").as_deref(),
            Some("人物/女性")
        );
        assert_eq!(renamed_tag("a/b/c", 2, "x").as_deref(), Some("x/c"));
        assert_eq!(renamed_tag("a/b", 1, &"字".repeat(64)), None);
    }

    #[test]
    fn edited_returns_none_when_unchanged_and_clear_record_when_empty() {
        let op = Op::Tags {
            add: vec![],
            remove: vec![tag_key("x")],
        };
        assert_eq!(edited(None, &op, 5), None);
        let r = Record {
            t: 1,
            tags: vec!["x".into()],
            fp: None,
            ..Default::default()
        };
        assert_eq!(
            edited(Some(&r), &op, 5),
            Some(Record {
                t: 5,
                ..Default::default()
            })
        );
    }

    #[test]
    fn prepare_rejects_bad_rating_and_trims_note() {
        assert!(prepare(&EditOp::Rating(Some(0))).is_none());
        assert!(prepare(&EditOp::Rating(Some(6))).is_none());
        assert!(matches!(
            prepare(&EditOp::Rating(None)),
            Some(Op::Rating(None))
        ));
        let long = "字".repeat(MAX_NOTE_CHARS + 10);
        match prepare(&EditOp::Note(long)) {
            Some(Op::Note(Some(n))) => assert_eq!(n.chars().count(), MAX_NOTE_CHARS),
            _ => panic!(),
        }
    }
}
