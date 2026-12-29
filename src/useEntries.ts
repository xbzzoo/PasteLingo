import { useCallback, useRef, useState } from "react";
import {
  type Cursor,
  deleteItem,
  deleteTranslation,
  type Entry,
  type Filter,
  getOverview,
  listItems,
  listTranslations,
  type Overview,
  type Tab,
} from "./api";

/** 每页条数。一屏放 5～8 张卡，60 条够翻好几屏 */
const PAGE_SIZE = 60;
/** 正在看什么。类型筛选只对剪贴板有意义 */
export interface View {
  tab: Tab;
  filter: Filter;
}

/** 列表连同加载它时用的条件，翻页时沿用同一组条件 */
interface ListState {
  items: Entry[];
  hasMore: boolean;
  view: View;
  search: string;
}

const loadPage = (
  view: View,
  search: string,
  cursor: Cursor | null,
): Promise<Entry[]> =>
  view.tab === "translation"
    ? listTranslations(search, cursor, PAGE_SIZE)
    : listItems(view.filter, search, cursor, PAGE_SIZE);

/** 面板里的记录：从头加载、翻页、删除 */
export function useEntries(initial: View) {
  const [list, setList] = useState<ListState>({
    items: [],
    hasMore: false,
    view: initial,
    search: "",
  });
  const [overview, setOverview] = useState<Overview | null>(null);
  /** 每次从头加载 +1，晚到的旧结果直接丢弃 */
  const generation = useRef(0);
  /** 正在翻页或正在从头加载时为 true，避免拿旧列表的游标去翻新条件的页 */
  const loading = useRef(false);

  /** 从第一页重新加载列表和计数。返回第一页；被更新的加载取代时返回 null */
  const reload = useCallback(async (nextView: View, search: string) => {
    const gen = ++generation.current;
    loading.current = true;
    try {
      const [items, nextOverview] = await Promise.all([
        loadPage(nextView, search, null),
        getOverview(search),
      ]);
      if (gen !== generation.current) return null;
      setList({
        items,
        hasMore: items.length === PAGE_SIZE,
        view: nextView,
        search,
      });
      setOverview(nextOverview);
      return items;
    } catch (err) {
      console.error("load items failed", err);
      return null;
    } finally {
      if (gen === generation.current) loading.current = false;
    }
  }, []);

  /** 接着最后一条往后取一页（游标分页，翻多深都一样快） */
  const loadMore = useCallback(async () => {
    const last = list.items.at(-1);
    if (loading.current || !list.hasMore || !last) return;
    const gen = generation.current;
    loading.current = true;
    try {
      const page = await loadPage(list.view, list.search, {
        updatedAt: last.updatedAt,
        id: last.id,
      });
      if (gen !== generation.current) return;
      setList((prev) => ({
        ...prev,
        items: [...prev.items, ...page],
        hasMore: page.length === PAGE_SIZE,
      }));
    } catch (err) {
      console.error("load more failed", err);
    } finally {
      if (gen === generation.current) loading.current = false;
    }
  }, [list]);

  const remove = async (item: Entry, search: string) => {
    try {
      if (item.kind === "translation") await deleteTranslation(item.id);
      else await deleteItem(item.id);
      // 本地摘掉即可，不必整页重载；计数单独刷新
      setList((prev) => ({
        ...prev,
        items: prev.items.filter((i) => i.id !== item.id),
      }));
      setOverview(await getOverview(search));
    } catch (err) {
      console.error("delete failed", err);
    }
  };

  return { list, overview, reload, loadMore, remove };
}
