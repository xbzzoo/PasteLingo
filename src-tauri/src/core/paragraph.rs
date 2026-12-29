//! 把 OCR 的逐行结果拼回段落。
//!
//! OCR 按视觉行返回，直接翻译会把一句话拆碎。只按上下顺序处理，不识别分栏。

use super::geometry::Rect;

/// 一行识别结果。rect 为像素坐标，原点在左上角。
#[derive(Debug, Clone)]
pub struct TextLine {
    pub text: String,
    pub rect: Rect,
}

impl TextLine {
    fn mid_y(&self) -> f64 {
        self.rect.y + self.rect.height / 2.0
    }
    fn right(&self) -> f64 {
        self.rect.x + self.rect.width
    }
    fn bottom(&self) -> f64 {
        self.rect.y + self.rect.height
    }
}

pub fn merge(mut lines: Vec<TextLine>) -> String {
    lines.sort_by(|a, b| a.mid_y().total_cmp(&b.mid_y()));
    let rows = merge_rows(lines);
    let right_edge = rows.iter().map(TextLine::right).fold(0.0, f64::max);

    let mut out = String::new();
    let mut previous: Option<&TextLine> = None;
    for row in &rows {
        if let Some(p) = previous {
            if is_wrapped(p, row, right_edge) {
                // 中文、日文换行处不加空格，其余语言加
                let cjk = out.chars().last().is_some_and(is_cjk)
                    || row.text.chars().next().is_some_and(is_cjk);
                if !cjk {
                    out.push(' ');
                }
            } else {
                out.push('\n');
            }
        }
        out.push_str(&row.text);
        previous = Some(row);
    }
    out
}

/// 同一水平线上的碎片合成一行。
fn merge_rows(lines: Vec<TextLine>) -> Vec<TextLine> {
    let mut rows: Vec<TextLine> = Vec::new();
    for line in lines {
        match rows.last_mut() {
            Some(last)
                if (last.mid_y() - line.mid_y()).abs()
                    < last.rect.height.min(line.rect.height) * 0.5 =>
            {
                let x = last.rect.x.min(line.rect.x);
                let y = last.rect.y.min(line.rect.y);
                let rect = Rect {
                    x,
                    y,
                    width: last.right().max(line.right()) - x,
                    height: last.bottom().max(line.bottom()) - y,
                };
                last.text = if last.rect.x <= line.rect.x {
                    format!("{} {}", last.text, line.text)
                } else {
                    format!("{} {}", line.text, last.text)
                };
                last.rect = rect;
            }
            _ => rows.push(line),
        }
    }
    rows
}

/// 行距近、字号接近、左对齐，且上一行写到了右边缘 → 是自动换行。
fn is_wrapped(previous: &TextLine, row: &TextLine, right_edge: f64) -> bool {
    let small = previous.rect.height.min(row.rect.height);
    let large = previous.rect.height.max(row.rect.height);
    row.rect.y - previous.bottom() < small * 0.75
        && large < small * 1.4
        && (previous.rect.x - row.rect.x).abs() < small * 2.5
        && previous.right() > right_edge - (small * 6.0).max(right_edge * 0.15)
        && !starts_with_bullet(&row.text)
}

/// `• xx`、`- xx`、`1. xx`、`2、xx`
fn starts_with_bullet(text: &str) -> bool {
    let text = text.trim_start();
    if text.starts_with(['•', '·', '●', '▪', '◦', '‣', '*', '–', '—', '-']) {
        return true;
    }
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = text.len() - rest.len();
    let mut chars = rest.chars();
    // 分隔符后面还是数字的是小数（3.14），不是编号
    (1..=2).contains(&digits)
        && chars.next().is_some_and(|c| ".)、".contains(c))
        && !chars.next().is_some_and(|c| c.is_ascii_digit())
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: f64, y: f64, width: f64, height: f64) -> TextLine {
        TextLine {
            text: text.to_owned(),
            rect: Rect {
                x,
                y,
                width,
                height,
            },
        }
    }

    #[test]
    fn joins_wrapped_lines() {
        assert_eq!(
            merge(vec![
                line("The quick brown", 0.0, 0.0, 400.0, 20.0),
                line("fox jumps.", 0.0, 28.0, 150.0, 20.0),
                line("Next.", 0.0, 80.0, 60.0, 20.0),
            ]),
            "The quick brown fox jumps.\nNext."
        );
    }

    /// 实测数据：空行间距 30、行高 34，且上一段末行接近右边缘，仍应分段。
    #[test]
    fn blank_line_starts_new_paragraph() {
        assert_eq!(
            merge(vec![
                line("甲", 30.0, 31.0, 696.0, 36.0),
                line("乙", 29.0, 66.0, 576.0, 36.0),
                line("丙", 30.0, 132.0, 256.0, 34.0),
            ]),
            "甲乙\n丙"
        );
    }

    #[test]
    fn keeps_short_lines_titles_and_bullets_apart() {
        assert_eq!(
            merge(vec![
                line("File", 0.0, 0.0, 40.0, 20.0),
                line("Edit", 0.0, 28.0, 40.0, 20.0),
                line("A much longer menu entry", 0.0, 56.0, 400.0, 20.0),
            ]),
            "File\nEdit\nA much longer menu entry"
        );
        assert_eq!(
            merge(vec![
                line("Title", 0.0, 0.0, 400.0, 40.0),
                line("body", 0.0, 48.0, 390.0, 20.0)
            ]),
            "Title\nbody"
        );
        assert_eq!(
            merge(vec![
                line("1. one", 0.0, 0.0, 400.0, 20.0),
                line("2. two", 0.0, 28.0, 390.0, 20.0)
            ]),
            "1. one\n2. two"
        );
        assert!(!starts_with_bullet("3.14 is pi"));
    }

    #[test]
    fn orders_fragments_on_the_same_row() {
        assert_eq!(
            merge(vec![
                line("right", 200.0, 1.0, 50.0, 20.0),
                line("left", 0.0, 0.0, 50.0, 20.0)
            ]),
            "left right"
        );
        assert_eq!(merge(vec![]), "");
    }
}
