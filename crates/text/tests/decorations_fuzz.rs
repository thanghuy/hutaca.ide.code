//! The interval tree of decorations against a plain list: random decorations, edits, moves and removals; after
//! each step every decoration and every range query must agree, and the tree must keep its invariants.

use std::ops::Range;

use hutaca_text::{
    ContentChange, DecorationId, DecorationOptions, Decorations, Edit, Stickiness, TextModel, cursor::Tracked,
};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const ALPHABET: [&str; 6] = ["a", "b", "é", "😀", "\n", " "];
const STICKINESS: [Stickiness; 4] = [
    Stickiness::AlwaysGrowsWhenTypingAtEdges,
    Stickiness::NeverGrowsWhenTypingAtEdges,
    Stickiness::GrowsOnlyWhenTypingBefore,
    Stickiness::GrowsOnlyWhenTypingAfter,
];

fn random_text(rng: &mut Rng, max: usize) -> String {
    (0..rng.below(max + 1)).map(|_| ALPHABET[rng.below(ALPHABET.len())]).collect()
}

fn boundaries(s: &str) -> Vec<usize> {
    (0..=s.len()).filter(|&i| s.is_char_boundary(i)).collect()
}

fn random_range(rng: &mut Rng, s: &str) -> Range<usize> {
    let b = boundaries(s);
    let (x, y) = (b[rng.below(b.len())], b[rng.below(b.len())]);
    x.min(y)..x.max(y)
}

fn random_options(rng: &mut Rng) -> DecorationOptions {
    DecorationOptions::new(STICKINESS[rng.below(4)]).collapsing(rng.below(4) == 0)
}

/// The list: what each decoration should be.
#[derive(Clone)]
struct Plain {
    id: DecorationId,
    owner: u32,
    range: Range<usize>,
    options: DecorationOptions,
}

/// `acceptReplace` done the slow way: every decoration looked at.
fn plain_accept(list: &mut [Plain], change: &ContentChange) {
    let (offset, end) = (change.range.start, change.range.end);
    let delta = change.text.len() as isize - change.old_text.len() as isize;
    for p in list {
        if p.range.start <= end && p.range.end >= offset {
            if p.options.collapse_on_replace_edit && offset <= p.range.start && p.range.end <= end {
                p.range = offset..offset;
            } else {
                let mut t = Tracked::new(p.range.start, p.range.end, p.options.stickiness);
                t.accept(change);
                p.range = t.start..t.end;
            }
        } else if p.range.start > end {
            p.range = p.range.start.checked_add_signed(delta).unwrap()..p.range.end.checked_add_signed(delta).unwrap();
        }
    }
}

fn sorted(list: &[Plain], range: Range<usize>, owner: u32) -> Vec<(DecorationId, Range<usize>)> {
    let mut v: Vec<_> = list
        .iter()
        .filter(|p| p.range.start <= range.end && p.range.end >= range.start)
        .filter(|p| owner == 0 || p.owner == 0 || p.owner == owner)
        .map(|p| (p.id, p.range.clone()))
        .collect();
    v.sort_by_key(|(id, r)| (r.start, r.end, *id));
    v
}

fn compare(tree: &Decorations, list: &[Plain], text: &str, rng: &mut Rng, context: &str) {
    tree.check();
    let all: Vec<_> = tree.all(0).into_iter().map(|d| (d.id, d.range)).collect();
    assert_eq!(all, sorted(list, 0..usize::MAX, 0), "{context}");
    for p in list {
        assert_eq!(tree.range(p.id), Some(p.range.clone()), "{context}");
    }
    for _ in 0..3 {
        let range = random_range(rng, text);
        let owner = rng.below(3) as u32;
        let found: Vec<_> = tree.in_range(range.clone(), owner).into_iter().map(|d| (d.id, d.range)).collect();
        assert_eq!(found, sorted(list, range.clone(), owner), "{context}: query {range:?} owner {owner}");
    }
}

#[test]
fn tree_matches_a_list() {
    for seed in 1..=60u64 {
        let mut rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d));
        let mut text = random_text(&mut rng, 40);
        let mut tree = Decorations::new();
        let mut list: Vec<Plain> = Vec::new();
        for step in 0..300 {
            let context = format!("seed {seed} step {step}");
            match rng.below(10) {
                0..=2 => {
                    let range = random_range(&mut rng, &text);
                    let owner = rng.below(3) as u32;
                    let options = random_options(&mut rng);
                    let id = tree.add(owner, range.clone(), options);
                    list.push(Plain { id, owner, range, options });
                }
                3 if !list.is_empty() => {
                    let i = rng.below(list.len());
                    assert!(tree.remove(list.remove(i).id));
                }
                4 if !list.is_empty() => {
                    let i = rng.below(list.len());
                    let range = random_range(&mut rng, &text);
                    assert!(tree.set_range(list[i].id, range.clone()));
                    list[i].range = range;
                }
                5 => {
                    // Replace some of one owner's decorations: the new ones take over the old ids.
                    let owner = 1 + rng.below(2) as u32;
                    let old: Vec<DecorationId> =
                        list.iter().filter(|p| p.owner == owner && rng.below(2) == 0).map(|p| p.id).collect();
                    let new: Vec<_> =
                        (0..rng.below(4)).map(|_| (random_range(&mut rng, &text), random_options(&mut rng))).collect();
                    let ids = tree.delta(owner, &old, new.clone());
                    assert_eq!(ids.len(), new.len());
                    for (i, id) in old.iter().enumerate() {
                        if i >= new.len() {
                            list.retain(|p| p.id != *id);
                        }
                    }
                    for (i, (id, (range, options))) in ids.iter().zip(new).enumerate() {
                        if i < old.len() {
                            assert_eq!(*id, old[i]);
                            list.retain(|p| p.id != *id);
                        }
                        list.push(Plain { id: *id, owner, range, options });
                    }
                }
                _ => {
                    let range = random_range(&mut rng, &text);
                    let new = random_text(&mut rng, 5);
                    let change = ContentChange {
                        old_text: text[range.clone()].to_string(),
                        range: range.clone(),
                        text: new.clone(),
                        force_move_markers: rng.below(5) == 0,
                    };
                    text.replace_range(range, &new);
                    tree.accept_change(&change);
                    plain_accept(&mut list, &change);
                }
            }
            compare(&tree, &list, &text, &mut rng, &context);
        }
    }
}

/// Through the model: groups of edits, undo and redo, and a change of line ending move the decorations as
/// the list says when it is given the same steps.
#[test]
fn model_moves_decorations_through_undo_and_line_endings() {
    for seed in 1..=40u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut model: TextModel = TextModel::new(&random_text(&mut rng, 30).replace('\n', " "));
        let mut list: Vec<Plain> = Vec::new();
        for _ in 0..8 {
            let text = model.text();
            let range = random_range(&mut rng, &text);
            let options = random_options(&mut rng);
            let id = model.add_decoration(1, range.clone(), options);
            list.push(Plain { id, owner: 1, range, options });
        }
        for step in 0..120 {
            let context = format!("seed {seed} step {step}");
            let content = match rng.below(6) {
                0 => model.undo().map(|r| r.content).unwrap_or_default(),
                1 => model.redo().map(|r| r.content).unwrap_or_default(),
                _ => {
                    let text = model.text();
                    let mut cuts: Vec<usize> = (0..2 * (1 + rng.below(3)))
                        .map(|_| {
                            let b = boundaries(&text);
                            b[rng.below(b.len())]
                        })
                        .collect();
                    cuts.sort();
                    let edits = cuts
                        .chunks(2)
                        .map(|c| Edit::new(c[0]..c[1], random_text(&mut rng, 4).replace('\n', " ")))
                        .collect();
                    if rng.below(4) == 0 {
                        model.push_stack_element();
                    }
                    model.push_edits(None, edits, |_, _| None).unwrap().1.content
                }
            };
            for change in &content {
                plain_accept(&mut list, change);
            }
            let text = model.text();
            compare(model.decorations(), &list, &text, &mut rng, &context);
        }
    }
}

#[test]
fn line_ending_change_keeps_lines_and_columns() {
    let mut model: TextModel = TextModel::new("ab\ncd\nef");
    let a = model.add_decoration(0, 4..7, DecorationOptions::default());
    model.set_eol(hutaca_text::Eol::CrLf);
    assert_eq!(model.text(), "ab\r\ncd\r\nef");
    assert_eq!(model.decoration_range(a), Some(5..9));
    model.set_eol(hutaca_text::Eol::Lf);
    assert_eq!(model.decoration_range(a), Some(4..7));
}
