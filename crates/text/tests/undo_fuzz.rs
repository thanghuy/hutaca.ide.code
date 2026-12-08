//! Random groups of edits, undo stops, undo and redo; a list of the text before and after each undo step says
//! what every undo and redo must give back.

use hutaca_text::{Edit, Eol, TextBufferBuilder, TextChange, TextModel, compress};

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

const ALPHABET: [&str; 7] = ["a", "b", "é", "😀", "\n", "\r\n", " "];

fn random_text(rng: &mut Rng, max: usize) -> String {
    (0..rng.below(max + 1)).map(|_| ALPHABET[rng.below(ALPHABET.len())]).collect()
}

/// Char boundaries of `s`, not between `\r` and `\n`.
fn boundaries(s: &str) -> Vec<usize> {
    let b = s.as_bytes();
    (0..=s.len())
        .filter(|&i| s.is_char_boundary(i) && !(i > 0 && b[i - 1] == b'\r' && b.get(i) == Some(&b'\n')))
        .collect()
}

/// Up to `max` edits that do not overlap, in random order.
fn random_edits(rng: &mut Rng, s: &str, max: usize) -> Vec<Edit> {
    let b = boundaries(s);
    let mut picks: Vec<usize> = (0..2 * (1 + rng.below(max))).map(|_| b[rng.below(b.len())]).collect();
    picks.sort();
    let mut edits: Vec<Edit> = picks.chunks(2).map(|p| Edit::new(p[0]..p[1], random_text(rng, 4))).collect();
    for i in (1..edits.len()).rev() {
        edits.swap(i, rng.below(i + 1));
    }
    edits
}

struct Step {
    before: String,
    after: String,
    open: bool,
}

#[test]
fn undo_and_redo_give_back_every_text() {
    for seed in 1..=200u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut m: TextModel<usize> = TextModel::new(&random_text(&mut rng, 20));
        let (mut past, mut future): (Vec<Step>, Vec<Step>) = (Vec::new(), Vec::new());
        let mut cursor = 0;
        for i in 0..150 {
            let what = format!("seed {seed}, step {i}");
            let before = m.text();
            match rng.below(10) {
                0..=4 => {
                    let edits = random_edits(&mut rng, &before, 3);
                    cursor += 1;
                    let after_cursor = cursor;
                    let (got, _) = m.push_edits(Some(cursor), edits, |_, _| Some(after_cursor)).unwrap();
                    assert_eq!(got, Some(after_cursor));
                    let after = m.text();
                    match past.last_mut() {
                        Some(last) if future.is_empty() && last.open => last.after = after,
                        _ => {
                            future.clear();
                            past.push(Step { before, after, open: true });
                        }
                    }
                }
                5 | 6 => {
                    m.push_stack_element();
                    if let (Some(last), true) = (past.last_mut(), future.is_empty()) {
                        last.open = false;
                    }
                }
                7 | 8 => {
                    let undone = m.undo();
                    assert_eq!(undone.is_some(), !past.is_empty(), "{what}");
                    if let Some(mut step) = past.pop() {
                        assert_eq!(m.text(), step.before, "{what}: undo");
                        step.open = false;
                        future.push(step);
                    }
                }
                _ => {
                    let redone = m.redo();
                    assert_eq!(redone.is_some(), !future.is_empty(), "{what}");
                    if let Some(step) = future.pop() {
                        assert_eq!(m.text(), step.after, "{what}: redo");
                        past.push(step);
                    }
                }
            }
            m.tree().check();
        }
        // All the way back, then all the way forward; equal texts have equal alternative versions.
        let end = (m.text(), m.alternative_version_id());
        while m.undo().is_some() {}
        if let Some(first) = past.first() {
            assert_eq!(m.text(), first.before, "seed {seed}: everything undone");
        }
        while m.redo().is_some() {}
        if past.len() + future.len() > 0 {
            let last = future.first().or(past.last()).unwrap();
            assert_eq!(m.text(), last.after, "seed {seed}: everything redone");
        }
        if future.is_empty() {
            assert_eq!((m.text(), m.alternative_version_id()), end, "seed {seed}");
        }
    }
}

/// Applies `changes` (sorted, from one text to the next) to `s`, going forward or back.
fn replay(s: &str, changes: &[TextChange], forward: bool) -> String {
    let mut out = s.to_string();
    for c in changes.iter().rev() {
        let e = if forward { c.redo_edit() } else { c.undo_edit() };
        out.replace_range(e.range, &e.text);
    }
    out
}

/// The changes of a group of sorted edits on `s`, as `TextModel` makes them, and the text after.
fn group(rng: &mut Rng, s: &str) -> (Vec<TextChange>, String) {
    let mut edits = random_edits(rng, s, 4);
    edits.sort_by_key(|e| (e.range.end, e.range.start));
    let mut b = TextBufferBuilder::new();
    b.accept_chunk(s);
    let mut m: TextModel = TextModel::from_built(b.finish(false, Eol::Lf));
    let mut changes = m.apply_edits(edits).unwrap().changes;
    changes.sort_by_key(|c| c.old_offset);
    (changes, m.text())
}

#[test]
fn compressed_changes_take_the_first_text_to_the_last_and_back() {
    for seed in 1..=2000u64 {
        let mut rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d));
        let a = random_text(&mut rng, 12);
        let (first, b) = group(&mut rng, &a);
        let (second, c) = group(&mut rng, &b);
        let both = compress(first, second);
        assert_eq!(replay(&a, &both, true), c, "seed {seed}: {a:?} → {c:?} with {both:?}");
        assert_eq!(replay(&c, &both, false), a, "seed {seed}: back");
        assert!(both.windows(2).all(|w| w[0].old_end() < w[1].old_offset), "seed {seed}: sorted, apart");
    }
}
