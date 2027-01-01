//! Undo and redo of what the user changes in the library.
//!
//! Before a change the library's records are captured as a [`Snapshot`];
//! after it, a second one. [`Step::between`] keeps only the records that
//! differ, as they were before and after: a step costs what it changed, and
//! whatever the database removed along with it (a deleted collection's
//! subcollections and memberships, a deleted paper's highlights) is in it
//! too. [`Store::undo`] writes a step's before back, [`Store::redo`] its
//! after. Records go back through the database's ordinary writes, so sync
//! sees them as any other change.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::db::Result;
use crate::model::{
    Collection, CollectionId, Highlight, OutlineEntry, Paper, PaperId, ReadingPosition, Tag, TagId,
};
use crate::store::Store;

/// The library's records at one moment.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    papers: HashMap<PaperId, Paper>,
    collections: HashMap<CollectionId, Collection>,
    tags: HashMap<TagId, Tag>,
    in_collections: HashSet<(PaperId, CollectionId)>,
    in_tags: HashSet<(PaperId, TagId)>,
    /// By `uid`.
    highlights: HashMap<String, Highlight>,
    outlines: HashMap<PaperId, Vec<OutlineEntry>>,
    positions: HashMap<PaperId, ReadingPosition>,
}

impl Snapshot {
    pub fn take(store: &Store) -> Result<Snapshot> {
        let lib = &store.lib;
        let pairs = |m: &HashMap<PaperId, Vec<uuid::Uuid>>| {
            m.iter()
                .flat_map(|(p, ids)| ids.iter().map(move |i| (*p, *i)))
                .collect()
        };
        Ok(Snapshot {
            papers: lib.papers.iter().map(|p| (p.id, p.clone())).collect(),
            collections: lib.collections.iter().map(|c| (c.id, c.clone())).collect(),
            tags: lib.tags.iter().map(|t| (t.id, t.clone())).collect(),
            in_collections: pairs(&lib.paper_collections),
            in_tags: pairs(&lib.paper_tags),
            highlights: store.db().all_highlights()?.into_iter().collect(),
            outlines: store.db().all_outlines()?.into_iter().collect(),
            positions: lib.reading_positions.clone(),
        })
    }
}

/// Records as one side of a step has them: `None`, not there.
type Records<K, V> = Vec<(K, Option<V>)>;
/// Memberships, with whether each held.
type Members<K> = Vec<(K, bool)>;

/// One side of a [`Step`]: each record it touched as it was then (`None`:
/// not there), and each membership with whether it held.
#[derive(Debug, Clone, Default, PartialEq)]
struct Side {
    papers: Records<PaperId, Paper>,
    collections: Records<CollectionId, Collection>,
    tags: Records<TagId, Tag>,
    in_collections: Members<(PaperId, CollectionId)>,
    in_tags: Members<(PaperId, TagId)>,
    highlights: Records<String, Highlight>,
    outlines: Records<PaperId, Vec<OutlineEntry>>,
    positions: Records<PaperId, ReadingPosition>,
}

/// A change that can be undone and redone.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    before: Side,
    after: Side,
}

/// The keys whose records differ between `a` and `b`.
fn changed<K: Eq + Hash + Clone, V: PartialEq>(a: &HashMap<K, V>, b: &HashMap<K, V>) -> Vec<K> {
    let mut keys: Vec<K> = a
        .iter()
        .filter(|(k, v)| b.get(*k) != Some(*v))
        .map(|(k, _)| k.clone())
        .collect();
    keys.extend(b.keys().filter(|k| !a.contains_key(*k)).cloned());
    keys
}

/// The records that differ between `a` and `b`, as each has them.
fn sides<K: Eq + Hash + Clone, V: PartialEq + Clone>(
    a: &HashMap<K, V>,
    b: &HashMap<K, V>,
) -> (Records<K, V>, Records<K, V>) {
    changed(a, b)
        .into_iter()
        .map(|k| {
            let (old, new) = (a.get(&k).cloned(), b.get(&k).cloned());
            ((k.clone(), old), (k, new))
        })
        .unzip()
}

/// The memberships that differ between `a` and `b`.
fn members<K: Eq + Hash + Copy>(a: &HashSet<K>, b: &HashSet<K>) -> (Members<K>, Members<K>) {
    a.symmetric_difference(b)
        .map(|k| ((*k, a.contains(k)), (*k, b.contains(k))))
        .unzip()
}

/// Whether all that differs is where the PDF is and when it was last read:
/// Trellis copies and reads PDFs in the background, which is no change of the
/// user's to take back.
fn same_but_for_pdf(a: &Option<Paper>, b: &Option<Paper>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    let mut a = a.clone();
    a.pdf_path = b.pdf_path.clone();
    a.pdf_mtime = b.pdf_mtime;
    a == *b
}

impl Step {
    /// What changed from `before` to `after`; `None` when nothing did.
    pub fn between(before: &Snapshot, after: &Snapshot) -> Option<Step> {
        let (bp, ap): (Records<_, _>, Records<_, _>) = {
            let (b, a) = sides(&before.papers, &after.papers);
            b.into_iter()
                .zip(a)
                .filter(|((_, b), (_, a))| !same_but_for_pdf(b, a))
                .unzip()
        };
        let (bc, ac) = sides(&before.collections, &after.collections);
        let (bt, at) = sides(&before.tags, &after.tags);
        let (bic, aic) = members(&before.in_collections, &after.in_collections);
        let (bit, ait) = members(&before.in_tags, &after.in_tags);
        let (bh, ah) = sides(&before.highlights, &after.highlights);
        let (bo, ao) = sides(&before.outlines, &after.outlines);
        let (bpos, apos) = sides(&before.positions, &after.positions);
        let step = Step {
            before: Side {
                papers: bp,
                collections: bc,
                tags: bt,
                in_collections: bic,
                in_tags: bit,
                highlights: bh,
                outlines: bo,
                positions: bpos,
            },
            after: Side {
                papers: ap,
                collections: ac,
                tags: at,
                in_collections: aic,
                in_tags: ait,
                highlights: ah,
                outlines: ao,
                positions: apos,
            },
        };
        (step.before != Side::default()).then_some(step)
    }
}

impl Store {
    /// Puts back the library as it was before `step`.
    pub fn undo(&mut self, step: &Step) -> Result<()> {
        self.write_side(&step.before)
    }

    /// Makes `step` again.
    pub fn redo(&mut self, step: &Step) -> Result<()> {
        self.write_side(&step.after)
    }

    fn write_side(&mut self, side: &Side) -> Result<()> {
        self.batch(|s| {
            let db = s.db();
            let has_tag: HashSet<TagId> = s.lib.tags.iter().map(|t| t.id).collect();
            let has_collection: HashSet<CollectionId> =
                s.lib.collections.iter().map(|c| c.id).collect();
            let has_paper: HashSet<PaperId> = s.lib.papers.iter().map(|p| p.id).collect();
            // A highlight's row id by its uid, as the database has them now.
            let highlight_rows: HashMap<String, i64> = db
                .all_highlights()?
                .into_iter()
                .map(|(uid, h)| (uid, h.id))
                .collect();

            // Records that come back or change, parents before what refers
            // to them.
            for (id, t) in &side.tags {
                match t {
                    Some(t) if has_tag.contains(id) => db.update_tag(t)?,
                    Some(t) => db.insert_tag(t)?,
                    None => {}
                }
            }
            let mut collections: Vec<&Collection> = side
                .collections
                .iter()
                .filter_map(|(_, c)| c.as_ref())
                .collect();
            // A parent before its children: those whose parent is not among
            // them go first.
            let coming: HashSet<CollectionId> = collections.iter().map(|c| c.id).collect();
            let mut placed: HashSet<CollectionId> = HashSet::new();
            while !collections.is_empty() {
                let (ready, rest): (Vec<&Collection>, Vec<&Collection>) =
                    collections.into_iter().partition(|c| {
                        c.parent
                            .is_none_or(|p| !coming.contains(&p) || placed.contains(&p))
                    });
                if ready.is_empty() {
                    // A cycle cannot come from the database; write the rest.
                    for c in rest {
                        write_collection(db, c, &has_collection)?;
                    }
                    break;
                }
                for c in ready {
                    write_collection(db, c, &has_collection)?;
                    placed.insert(c.id);
                }
                collections = rest;
            }
            for (id, p) in &side.papers {
                match p {
                    // Where its PDF is now stays: copying, renaming and
                    // organizing change files, which undo does not.
                    Some(p) if has_paper.contains(id) => db.update_paper(p)?,
                    Some(p) => db.insert_paper(p)?,
                    None => {}
                }
            }
            for ((p, c), on) in &side.in_collections {
                if *on {
                    db.add_to_collection(&[*p], *c)?;
                } else {
                    db.remove_from_collection(&[*p], *c)?;
                }
            }
            for ((p, t), on) in &side.in_tags {
                if *on {
                    db.add_tag(&[*p], *t)?;
                } else {
                    db.remove_tag(&[*p], *t)?;
                }
            }
            for (uid, h) in &side.highlights {
                match h {
                    Some(h) if highlight_rows.contains_key(uid) => {
                        db.update_highlight(h.id, &h.color, &h.note)?
                    }
                    Some(h) => db.restore_highlight(uid, h)?,
                    None => {}
                }
            }
            for (id, items) in &side.outlines {
                match items {
                    Some(items) => db.set_outline(*id, items)?,
                    None => db.set_outline(*id, &[])?,
                }
            }
            for (id, pos) in &side.positions {
                match pos {
                    Some(pos) => db.save_reading_position(*id, *pos)?,
                    None => db.delete_reading_position(*id)?,
                }
            }

            // Records that go, after what refers to them.
            for (uid, h) in &side.highlights {
                if h.is_none()
                    && let Some(row) = highlight_rows.get(uid)
                {
                    db.delete_highlight(*row)?;
                }
            }
            let gone_papers: Vec<PaperId> = side
                .papers
                .iter()
                .filter(|(_, p)| p.is_none())
                .map(|(id, _)| *id)
                .collect();
            db.delete_papers(&gone_papers)?;
            for (id, c) in &side.collections {
                if c.is_none() {
                    db.delete_collection(*id)?;
                }
            }
            for (id, t) in &side.tags {
                if t.is_none() {
                    db.delete_tag(*id)?;
                }
            }
            Ok(())
        })
    }
}

fn write_collection(
    db: &crate::db::Database,
    c: &Collection,
    has: &HashSet<CollectionId>,
) -> Result<()> {
    if has.contains(&c.id) {
        db.update_collection(c)
    } else {
        db.insert_collection(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Highlight;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        (dir, store)
    }

    /// Runs `f` as an undoable change and returns its step.
    fn change(s: &mut Store, f: impl FnOnce(&mut Store)) -> Step {
        let before = Snapshot::take(s).unwrap();
        f(s);
        let after = Snapshot::take(s).unwrap();
        Step::between(&before, &after).expect("something changed")
    }

    fn paper(s: &mut Store, title: &str) -> PaperId {
        let p = Paper::new(title);
        let id = p.id;
        s.add(
            crate::import::Incoming {
                paper: p,
                tags: vec![],
            },
            &[],
            &[],
            crate::store::Duplicate::Skip,
        )
        .unwrap();
        id
    }

    #[test]
    fn undoes_and_redoes_an_edit() {
        let (_d, mut s) = store();
        let id = paper(&mut s, "Old");
        let step = change(&mut s, |s| {
            let mut p = s.lib.paper(id).unwrap().clone();
            p.title = "New".into();
            s.update(&p).unwrap();
        });
        s.undo(&step).unwrap();
        assert_eq!(s.lib.paper(id).unwrap().title, "Old");
        s.redo(&step).unwrap();
        assert_eq!(s.lib.paper(id).unwrap().title, "New");
    }

    #[test]
    fn a_deleted_paper_comes_back_with_what_it_had() {
        let (_d, mut s) = store();
        let id = paper(&mut s, "Kept");
        let c = s.create_collection("Reading", None).unwrap();
        let t = s.create_tag("todo", None).unwrap();
        s.add_to_collection(&[id], c).unwrap();
        s.add_tag(&[id], t).unwrap();
        s.save_reading_position(id, ReadingPosition { page: 3, total: 9 })
            .unwrap();
        let outline = vec![OutlineEntry {
            title: "1 Introduction".into(),
            level: 0,
            page: 0,
        }];
        s.set_outline(id, &outline).unwrap();
        let h = s
            .add_highlight(Highlight {
                id: 0,
                paper_id: id,
                page_index: 0,
                quote: "a line".into(),
                occurrence: 0,
                color: "#ffd400".into(),
                note: "why".into(),
                created: 1,
            })
            .unwrap();

        let step = change(&mut s, |s| {
            s.delete(&[id], false).unwrap();
        });
        assert!(s.lib.paper(id).is_none());
        s.undo(&step).unwrap();
        assert_eq!(s.lib.paper(id).unwrap().title, "Kept");
        assert_eq!(s.lib.paper_collections[&id], vec![c]);
        assert_eq!(s.lib.paper_tags[&id], vec![t]);
        assert_eq!(s.lib.reading_positions[&id].page, 3);
        assert_eq!(s.highlights(id), vec![h]);
        assert_eq!(s.outline(id), outline);
        s.redo(&step).unwrap();
        assert!(s.lib.paper(id).is_none());
    }

    #[test]
    fn a_deleted_collection_comes_back_with_its_children() {
        let (_d, mut s) = store();
        let id = paper(&mut s, "Filed");
        let parent = s.create_collection("Thesis", None).unwrap();
        let child = s.create_collection("Background", Some(parent)).unwrap();
        s.add_to_collection(&[id], child).unwrap();
        let step = change(&mut s, |s| s.delete_collection(parent).unwrap());
        assert!(s.lib.collection(child).is_none());
        s.undo(&step).unwrap();
        assert_eq!(s.lib.collection(child).unwrap().parent, Some(parent));
        assert_eq!(s.lib.paper_collections[&id], vec![child]);
    }

    #[test]
    fn a_highlight_goes_and_comes_back_as_it_was() {
        let (_d, mut s) = store();
        let id = paper(&mut s, "Read");
        let mut h = Highlight {
            id: 0,
            paper_id: id,
            page_index: 2,
            quote: "a line".into(),
            occurrence: 0,
            color: "#ffd400".into(),
            note: String::new(),
            created: 1,
        };
        let step = change(&mut s, |s| h = s.add_highlight(h.clone()).unwrap());
        s.undo(&step).unwrap();
        assert!(s.highlights(id).is_empty());
        s.redo(&step).unwrap();
        assert_eq!(s.highlights(id), vec![h.clone()], "the same id again");

        let edit = change(&mut s, |s| {
            let mut changed = h.clone();
            changed.note = "why".into();
            s.update_highlight(&changed).unwrap();
        });
        s.undo(&edit).unwrap();
        assert_eq!(s.highlights(id)[0].note, "");
    }

    #[test]
    fn copying_a_pdf_in_is_not_undone() {
        let (dir, mut s) = store();
        let id = paper(&mut s, "Copied");
        let pdf = dir.path().join("original.pdf");
        std::fs::write(&pdf, b"content").unwrap();
        s.set_pdf(id, Some(pdf)).unwrap();
        let store_pdf = |s: &mut Store| {
            crate::files::store_outside(s.db(), &s.lib, &s.dir, &s.settings, &[id], |_| {});
            s.reload().unwrap();
            s.lib.paper(id).unwrap().pdf_path.clone().unwrap()
        };
        let before = Snapshot::take(&s).unwrap();
        let mut stored = None;
        let step = change(&mut s, |s| {
            s.set_rating(&[id], 4).unwrap();
            // Meanwhile, in the background.
            stored = Some(store_pdf(s));
        });
        s.undo(&step).unwrap();
        let p = s.lib.paper(id).unwrap();
        assert_eq!((p.rating, p.pdf_path.clone()), (0, stored));
        let mut only_copied = before.clone();
        only_copied.papers.get_mut(&id).unwrap().pdf_path = p.pdf_path.clone();
        assert!(Step::between(&before, &only_copied).is_none());
    }

    #[test]
    fn nothing_changed_is_no_step() {
        let (_d, s) = store();
        let a = Snapshot::take(&s).unwrap();
        assert!(Step::between(&a, &a).is_none());
    }
}
