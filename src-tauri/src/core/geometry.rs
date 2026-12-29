//! 窗口摆放。坐标统一为逻辑坐标，原点在左上角。

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// 光标所在的屏幕。由各平台给出（不同系统的坐标换算规则不一样）。
#[derive(Debug, Clone, Copy)]
pub struct Screen {
    /// 整块屏幕
    pub bounds: Rect,
    /// 去掉菜单栏、程序坞 / 任务栏之后的区域
    pub work: Rect,
    pub cursor: (f64, f64),
}

const CURSOR_GAP: f64 = 12.0;
const EDGE_GAP: f64 = 8.0;

/// 底部面板：全宽、贴底。
pub fn sheet(screen: &Screen, height: f64) -> Rect {
    let b = screen.bounds;
    let height = height.min(b.height);
    Rect {
        x: b.x,
        y: b.y + b.height - height,
        width: b.width,
        height,
    }
}

/// 翻译小窗：在光标右下方，放不下就往回挪，始终完整留在可用区域里。
pub fn popup(screen: &Screen, width: f64, height: f64) -> Rect {
    let w = screen.work;
    let height = height.min(w.height - EDGE_GAP * 2.0);
    let clamp = |value: f64, start: f64, room: f64| {
        value.min(start + room - EDGE_GAP).max(start + EDGE_GAP)
    };
    Rect {
        x: clamp(screen.cursor.0 + CURSOR_GAP, w.x, w.width - width),
        y: clamp(screen.cursor.1 + CURSOR_GAP, w.y, w.height - height),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(cursor: (f64, f64)) -> Screen {
        let rect = |y, height| Rect {
            x: -1440.0,
            y,
            width: 1440.0,
            height,
        };
        Screen {
            bounds: rect(0.0, 900.0),
            work: rect(25.0, 800.0),
            cursor,
        }
    }

    #[test]
    fn sheet_sticks_to_bottom() {
        let r = sheet(&screen((0.0, 0.0)), 360.0);
        assert_eq!(
            (r.x, r.y, r.width, r.height),
            (-1440.0, 540.0, 1440.0, 360.0)
        );
        assert_eq!(sheet(&screen((0.0, 0.0)), 2000.0).y, 0.0);
    }

    #[test]
    fn popup_follows_cursor_but_stays_on_screen() {
        let r = popup(&screen((-1000.0, 100.0)), 420.0, 200.0);
        assert_eq!((r.x, r.y), (-988.0, 112.0));
        let r = popup(&screen((-5.0, 820.0)), 420.0, 200.0);
        assert_eq!((r.x, r.y), (-428.0, 617.0));
        let r = popup(&screen((-1440.0, 0.0)), 420.0, 5000.0);
        assert_eq!((r.y, r.height), (33.0, 784.0));
    }
}
