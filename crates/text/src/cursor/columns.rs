//! Visible columns: where a character is drawn, counting tabs to their stop and wide characters as two
//! (`core/cursorColumns.ts`). Moving up and down keeps the visible column, not the byte column.

use super::chars::{graphemes, is_emoji_imprecise, is_full_width};

fn next_visible_column(c: char, visible: usize, tab_size: usize) -> usize {
    if c == '\t' {
        next_render_tab_stop(visible, tab_size)
    } else if is_full_width(c) || is_emoji_imprecise(c) {
        visible + 2
    } else {
        visible + 1
    }
}

/// The visible column of byte `column` of `line`, from 0. A grapheme counts by its first character.
pub fn visible_column(line: &str, column: usize, tab_size: usize) -> usize {
    let text = &line[..column.min(line.len())];
    graphemes(text).fold(0, |v, (c, _)| next_visible_column(c, v, tab_size))
}

/// The byte column of `line` drawn closest to visible column `visible` (the earlier one on a tie), or the end of
/// the line if it is shorter.
pub fn column_from_visible(line: &str, visible: usize, tab_size: usize) -> usize {
    if visible == 0 {
        return 0;
    }
    let (mut before_visible, mut before_column) = (0, 0);
    for (c, end) in graphemes(line) {
        let after_visible = next_visible_column(c, before_visible, tab_size);
        if after_visible >= visible {
            let before_delta = visible - before_visible;
            let after_delta = after_visible - visible;
            return if after_delta < before_delta { end } else { before_column };
        }
        before_visible = after_visible;
        before_column = end;
    }
    line.len()
}

pub fn next_render_tab_stop(visible: usize, tab_size: usize) -> usize {
    visible + tab_size - visible % tab_size
}

/// The tab stop before visible column `visible` (VS Code's `prevRenderTabStop`, which takes the column from 1).
pub fn prev_render_tab_stop(visible: usize, tab_size: usize) -> usize {
    visible.saturating_sub(1) / tab_size * tab_size * usize::from(visible > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_and_wide_characters() {
        assert_eq!(visible_column("\tab", 1, 4), 4);
        assert_eq!(visible_column("a\tb", 2, 4), 4);
        assert_eq!(visible_column("日本", 6, 4), 4);
        assert_eq!(visible_column("😀x", 4, 4), 2);
        assert_eq!(column_from_visible("\tab", 1, 4), 0, "nearer to the start of the tab");
        assert_eq!(column_from_visible("\tab", 3, 4), 1, "nearer to its end");
        assert_eq!(column_from_visible("\tab", 2, 4), 0, "a tie goes to the start");
        assert_eq!(column_from_visible("ab", 9, 4), 2);
        assert_eq!(prev_render_tab_stop(0, 4), 0);
        assert_eq!(prev_render_tab_stop(5, 4), 4);
        assert_eq!(prev_render_tab_stop(4, 4), 0);
    }
}
