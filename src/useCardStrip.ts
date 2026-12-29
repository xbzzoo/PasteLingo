import type { WheelEvent } from "react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

/** 卡片尺寸，与 styles.css 保持一致 */
const CARD_WIDTH = 236;
const CARD_GAP = 14;
const STRIDE = CARD_WIDTH + CARD_GAP;
const PADDING_X = 20;
/** 可视区左右各多渲染几张，快速滚动时不露白 */
const OVERSCAN = 3;
export const cardLeft = (index: number) => PADDING_X + index * STRIDE;
export const stripWidth = (count: number) =>
  PADDING_X * 2 + count * STRIDE - CARD_GAP;

/** 当前可见的卡片下标范围（不含 overscan） */
interface Range {
  first: number;
  last: number;
}

/** 横向卡片列表的滚动与虚拟化：只渲染 [start, end) 这一段，选中的卡片总在可视区里 */
export function useCardStrip(count: number, selected: number) {
  const listRef = useRef<HTMLElement>(null);
  const [range, setRange] = useState<Range>({ first: 0, last: 0 });

  const scrollToStart = useCallback(() => {
    if (listRef.current) listRef.current.scrollLeft = 0;
  }, []);

  // 记录可见范围。只在范围变化时更新 state，滚动中不会每帧重渲染
  useLayoutEffect(() => {
    const el = listRef.current;
    if (!el) return;
    const measure = () => {
      const first = Math.max(
        0,
        Math.floor((el.scrollLeft - PADDING_X) / STRIDE),
      );
      const last = Math.ceil(
        (el.scrollLeft + el.clientWidth - PADDING_X) / STRIDE,
      );
      setRange((prev) =>
        prev.first === first && prev.last === last ? prev : { first, last },
      );
    };
    measure();
    el.addEventListener("scroll", measure, { passive: true });
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => {
      el.removeEventListener("scroll", measure);
      observer.disconnect();
    };
  }, []);

  // 选中项滚进可视区。卡片是虚拟化的，不一定有 DOM，直接按下标算位置
  useEffect(() => {
    const el = listRef.current;
    if (!el) return;
    const left = PADDING_X + selected * STRIDE;
    const right = left + CARD_WIDTH;
    if (left - PADDING_X < el.scrollLeft) {
      el.scrollTo({ left: left - PADDING_X, behavior: "smooth" });
    } else if (right + PADDING_X > el.scrollLeft + el.clientWidth) {
      el.scrollTo({
        left: right + PADDING_X - el.clientWidth,
        behavior: "smooth",
      });
    }
  }, [selected]);

  // 横向列表：把鼠标滚轮的纵向滚动转成横向
  const onWheel = (event: WheelEvent<HTMLElement>) => {
    if (!listRef.current) return;
    if (Math.abs(event.deltaY) > Math.abs(event.deltaX)) {
      listRef.current.scrollLeft += event.deltaY;
    }
  };

  return {
    listRef,
    start: Math.max(0, range.first - OVERSCAN),
    end: Math.min(count, range.last + OVERSCAN),
    lastVisible: range.last,
    scrollToStart,
    onWheel,
  };
}
