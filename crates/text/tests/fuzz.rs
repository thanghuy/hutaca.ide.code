//! Random edits on a [`PieceTree`] and on a plain `String`; after each one they must agree on everything.

use hutaca_text::{PieceTree, Position};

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

const ALPHABETS: [&[&str]; 3] =
    [&["a", "b", "\r", "\n", "\r\n"], &["x", "y", " ", "\t", "\n", "\r\n"], &["a", "é", "中", "😀", "\r", "\n"]];

fn random_text(rng: &mut Rng, alphabet: &[&str], max: usize) -> String {
    (0..1 + rng.below(max)).map(|_| alphabet[rng.below(alphabet.len())]).collect()
}

/// A char boundary at or before `at`.
fn floor(s: &str, mut at: usize) -> usize {
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The model: line starts after each `\r\n`, `\r` or `\n`.
fn line_starts(s: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let mut out = vec![0];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') {
            i += 1;
            out.push(i + 1);
        } else if b[i] == b'\r' || b[i] == b'\n' {
            out.push(i + 1);
        }
        i += 1;
    }
    out
}

fn agree(tree: &PieceTree, s: &str, what: &str) {
    tree.check();
    assert_eq!(tree.text(), s, "{what}");
    assert_eq!(tree.len(), s.len(), "{what}");
    let starts = line_starts(s);
    assert_eq!(tree.line_count(), starts.len(), "{what}");
    for (i, &start) in starts.iter().enumerate() {
        assert_eq!(tree.line_start(i), start, "{what}: line {i}");
        let end = starts.get(i + 1).copied().unwrap_or(s.len());
        let content = s[start..end].trim_end_matches('\n').trim_end_matches('\r');
        assert_eq!(tree.line(i), content, "{what}: line {i}");
    }
    for offset in (0..=s.len()).filter(|&o| s.is_char_boundary(o)) {
        let line = starts.partition_point(|&x| x <= offset) - 1;
        let pos = Position::new(line, offset - starts[line]);
        assert_eq!(tree.position_at(offset), pos, "{what}: offset {offset}");
        assert_eq!(tree.offset_at(pos), offset, "{what}: {pos:?}");
    }
}

#[test]
fn random_edits_agree_with_a_string() {
    for seed in 1..=150u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let alphabet = ALPHABETS[seed as usize % ALPHABETS.len()];
        let chunks: Vec<String> = (0..rng.below(4)).map(|_| random_text(&mut rng, alphabet, 10)).collect();
        let mut s: String = chunks.concat();
        let mut tree = PieceTree::from_chunks(chunks);
        agree(&tree, &s, &format!("seed {seed}, built"));
        for step in 0..200 {
            if s.is_empty() || rng.below(10) < 6 {
                let at = floor(&s, rng.below(s.len() + 1));
                let text = random_text(&mut rng, alphabet, 6);
                tree.insert(at, &text);
                s.insert_str(at, &text);
            } else {
                let a = floor(&s, rng.below(s.len()));
                let b = floor(&s, (a + rng.below(12)).min(s.len()));
                tree.delete(a, b - a);
                s.replace_range(a..b, "");
            }
            if step % 10 == 0 || seed < 10 {
                agree(&tree, &s, &format!("seed {seed}, step {step}"));
            }
            if rng.below(8) == 0 {
                let a = floor(&s, rng.below(s.len() + 1));
                let b = floor(&s, (a + rng.below(30)).min(s.len()));
                assert_eq!(tree.slice(a..b), s[a..b], "seed {seed}, step {step}: slice");
            }
        }
        agree(&tree, &s, &format!("seed {seed}, end"));
    }
}

#[test]
fn many_edits_stay_fast_and_balanced() {
    // 20 000 edits at random places on a 1 MB file: the tree stays shallow, so this takes milliseconds.
    let line = "    let total = order.items.iter().map(|i| i.price).sum::<u64>();\r\n";
    let mut s = line.repeat(1_000_000 / line.len());
    let mut tree = PieceTree::from(s.as_str());
    let mut rng = Rng(42);
    for i in 0..20_000 {
        let at = rng.below(s.len() + 1);
        if i % 3 == 2 {
            let end = (at + 8).min(s.len());
            tree.delete(at, end - at);
            s.replace_range(at..end, "");
        } else {
            tree.insert(at, "x\n");
            s.insert_str(at, "x\n");
        }
    }
    assert_eq!(tree.text(), s);
    assert_eq!(tree.line_count(), line_starts(&s).len());
    tree.check();
}
