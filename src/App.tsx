import { listen } from "@tauri-apps/api/event";
import type { ChangeEvent, CompositionEvent, MouseEvent } from "react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  type Entry,
  EVENTS,
  hidePanel,
  openTranslation,
  pasteItem,
  pasteTranslation,
  showMenu,
  type Tab,
  translateItem,
} from "./api";
import { Card } from "./components/Card";
import { Empty } from "./components/Empty";
import { MoreIcon, SearchIcon, WarningIcon } from "./components/icons";
import { TranslationCard } from "./components/TranslationCard";
import { primaryKeycap, primaryPressed } from "./environment";
import { canTranslate, FILTERS, PERIOD_LABEL, TABS } from "./itemType";
import { cardLeft, stripWidth, useCardStrip } from "./useCardStrip";
import { useEntries, type View } from "./useEntries";

/** 离已加载末尾不到这么多张时，预取下一页 */
const PREFETCH = 15;
/**
 * 面板看不见时，记录变化后过这么久才刷新，连续变化只查一次。
 * 不等到弹出时再查：那样会先闪一下旧列表
 */
const HIDDEN_RELOAD_DELAY = 300;
/** 停止输入这么久后才搜索（一万条记录整表搜一遍约 30ms，不必每个键都查） */
const SEARCH_DELAY = 100;
/**
 * 搜索框刚被删空的这段时间里，⌫ 不删记录：连按 ⌫ 清空搜索词时多按一下，
 * 不该把选中的卡片删掉（删除没有撤销）
 */
const BACKSPACE_GUARD = 600;

/** 面板每次弹出时的样子 */
const HOME: View = { tab: "clipboard", filter: "all" };

export default function App() {
  const [view, setView] = useState<View>(HOME);
  /** 搜索框里的文字，包括输入法还没上屏的拼音 */
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);

  const inputRef = useRef<HTMLInputElement>(null);
  /** 事件回调里要读到最新的标签、筛选和搜索词 */
  const viewRef = useRef(view);
  const searchRef = useRef("");
  const searchTimer = useRef<number | undefined>(undefined);
  const composing = useRef(false);
  const visible = useRef(false);
  const hiddenReload = useRef<number | undefined>(undefined);
  /** 搜索框最近一次被编辑的时间，见 BACKSPACE_GUARD */
  const editedAt = useRef(0);

  const { list, overview, reload, loadMore, remove } = useEntries(HOME);
  const count = list.items.length;
  const { listRef, start, end, lastVisible, scrollToStart, onWheel } =
    useCardStrip(count, selected);
  const terms = useMemo(
    () => list.search.split(/\s+/).filter(Boolean),
    [list.search],
  );

  const changeView = useCallback(
    (next: View) => {
      viewRef.current = next;
      setView(next);
      setSelected(0);
      scrollToStart();
      void reload(next, searchRef.current);
    },
    [reload, scrollToStart],
  );

  /** 按新的搜索词从头加载 */
  const applySearch = useCallback(
    (text: string) => {
      window.clearTimeout(searchTimer.current);
      searchRef.current = text;
      setSelected(0);
      scrollToStart();
      return reload(viewRef.current, text);
    },
    [reload, scrollToStart],
  );

  const scheduleSearch = (text: string) => {
    window.clearTimeout(searchTimer.current);
    if (text === searchRef.current) return;
    searchTimer.current = window.setTimeout(
      () => void applySearch(text),
      SEARCH_DELAY,
    );
  };

  const handleQueryChange = (event: ChangeEvent<HTMLInputElement>) => {
    const text = event.target.value;
    setQuery(text);
    editedAt.current = Date.now();
    // 拼音还没上屏时不搜，等 compositionend
    if (!composing.current) scheduleSearch(text);
  };

  const handleCompositionEnd = (event: CompositionEvent<HTMLInputElement>) => {
    composing.current = false;
    scheduleSearch(event.currentTarget.value);
  };

  const clearQuery = () => {
    setQuery("");
    editedAt.current = Date.now();
    void applySearch("");
  };

  const focusSearch = () => inputRef.current?.focus();

  useEffect(() => {
    changeView(HOME);

    const unlisteners = [
      // 收起时已复位并加载好，这里再拉一次主要是刷新「x 分钟前」
      listen<Tab>(EVENTS.willShow, ({ payload: tab }) => {
        visible.current = true;
        window.clearTimeout(hiddenReload.current);
        focusSearch();
        if (tab === viewRef.current.tab) {
          void reload(viewRef.current, searchRef.current);
        } else {
          changeView({ tab, filter: "all" });
        }
      }),
      // 趁看不见时复位到「剪贴板 / 全部 / 不搜索 / 第一条 / 最左」，下次弹出不闪
      listen(EVENTS.didHide, () => {
        visible.current = false;
        window.clearTimeout(searchTimer.current);
        setQuery("");
        searchRef.current = "";
        changeView(HOME);
      }),
      listen(EVENTS.updated, () => {
        window.clearTimeout(hiddenReload.current);
        const refresh = () => void reload(viewRef.current, searchRef.current);
        if (visible.current) refresh();
        else hiddenReload.current = window.setTimeout(refresh, HIDDEN_RELOAD_DELAY);
      }),
      // 显示范围变了：回到第一条
      listen(EVENTS.settings, () => {
        setSelected(0);
        scrollToStart();
        void reload(viewRef.current, searchRef.current);
      }),
    ];
    // 面板成为键盘焦点窗口时，光标回到搜索框
    window.addEventListener("focus", focusSearch);

    return () => {
      for (const unlisten of unlisteners) void unlisten.then((off) => off());
      window.removeEventListener("focus", focusSearch);
    };
  }, [changeView, reload, scrollToStart]);

  // 快滚到（或用方向键选到）已加载的末尾时预取下一页
  useEffect(() => {
    if (list.hasMore && Math.max(lastVisible, selected) >= count - PREFETCH) {
      void loadMore();
    }
  }, [lastVisible, selected, count, list.hasMore, loadMore]);

  // 删除或切换后，选中下标可能越界
  useEffect(() => {
    if (selected > 0 && selected >= count) {
      setSelected(Math.max(0, count - 1));
    }
  }, [count, selected]);

  // 回车自动粘贴；双击只复制，避免粘进原 App 里没留意的输入框
  const paste = async (item: Entry, autoPaste = true) => {
    try {
      if (item.kind === "translation") {
        await pasteTranslation(item.id, autoPaste);
      } else {
        await pasteItem(item.id, autoPaste);
      }
    } catch (err) {
      console.error("paste failed", err);
    }
  };

  const translate = async (item: Entry) => {
    try {
      if (item.kind === "translation") await openTranslation(item.id);
      else if (canTranslate(item)) await translateItem(item.id);
    } catch (err) {
      console.error("translate failed", err);
    }
  };

  const openMenu = (
    event: MouseEvent<HTMLButtonElement>,
    menu: "settings" | "clean",
  ) => {
    const rect = event.currentTarget.getBoundingClientRect();
    void showMenu(menu, rect.left, rect.bottom + 4);
  };

  // 点卡片、按钮时不让搜索框失焦，否则接着打字就没地方去了
  const keepSearchFocus = (event: MouseEvent) => {
    if (event.target !== inputRef.current) event.preventDefault();
  };

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      // 输入法组字中（拼音还没上屏），方向键、回车、esc、删除都归输入法。
      // WebKit 里确认候选的那下回车 isComposing 已是 false，只能靠 keyCode 229 认出来
      if (event.isComposing || event.keyCode === 229) return;
      const current = list.items[selected];

      if (primaryPressed(event) && event.key.toLowerCase() === "t") {
        event.preventDefault();
        if (current) void translate(current);
        return;
      }

      switch (event.key) {
        case "ArrowRight":
          setSelected((i) => Math.max(0, Math.min(i + 1, count - 1)));
          break;
        case "ArrowLeft":
          setSelected((i) => Math.max(i - 1, 0));
          break;
        case "Enter":
          if (query !== searchRef.current) {
            // 打完字马上回车，防抖还没到点：先搜完再粘第一条，别粘成上一轮结果里的
            void applySearch(query).then((items) => {
              if (items?.[0]) void paste(items[0]);
            });
          } else if (current) {
            void paste(current);
          }
          break;
        case "Backspace":
        case "Delete": {
          // 搜索框有字时 ⌫ 是删字；加主修饰键任何时候都是删记录
          const typing =
            query !== "" ||
            event.repeat ||
            Date.now() - editedAt.current < BACKSPACE_GUARD;
          if (typing && !primaryPressed(event)) return;
          if (current) void remove(current, searchRef.current);
          break;
        }
        case "Escape":
          if (query) clearQuery();
          else void hidePanel();
          break;
        case "Tab": {
          if (!event.shiftKey) {
            changeView({
              tab: view.tab === "clipboard" ? "translation" : "clipboard",
              filter: "all",
            });
          } else if (view.tab === "clipboard") {
            const index = FILTERS.findIndex(({ key }) => key === view.filter);
            const next = FILTERS[(index + 1) % FILTERS.length];
            changeView({ tab: "clipboard", filter: next.key });
          }
          break;
        }
        default:
          // 搜索框万一失焦了（比如关掉菜单后），打字时把焦点拿回来，字照样落进去
          if (
            event.key.length === 1 &&
            !event.metaKey &&
            !event.ctrlKey &&
            document.activeElement !== inputRef.current
          ) {
            focusSearch();
          }
          return;
      }
      event.preventDefault();
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  });

  return (
    <div className="sheet" onMouseDown={keepSearchFocus}>
      <header className="toolbar">
        <div className="toolbar-start">
          <nav className="tabs">
            {TABS.map(({ key, label }) => (
              <button
                key={key}
                type="button"
                className={`tab${view.tab === key ? " active" : ""}`}
                onClick={() => changeView({ tab: key, filter: "all" })}
              >
                {label}
                <span className="chip-count">
                  {(key === "translation"
                    ? (overview?.translations ?? 0)
                    : (overview?.counts.all ?? 0)
                  ).toLocaleString()}
                </span>
              </button>
            ))}
          </nav>
          <label className={`search${query ? " filled" : ""}`}>
            <SearchIcon />
            <input
              ref={inputRef}
              value={query}
              placeholder={
                view.tab === "translation" ? "搜索原文或译文" : "搜索剪贴板"
              }
              spellCheck={false}
              autoComplete="off"
              autoCorrect="off"
              autoFocus
              onChange={handleQueryChange}
              onCompositionStart={() => {
                composing.current = true;
              }}
              onCompositionEnd={handleCompositionEnd}
            />
            {query ? (
              <button
                type="button"
                className="search-clear"
                title="清空"
                onClick={clearQuery}
              >
                ×
              </button>
            ) : null}
          </label>
          {view.tab === "clipboard" ? (
          <nav className="filters">
            {FILTERS.map(({ key, label }) => (
              <button
                key={key}
                type="button"
                className={`chip${view.filter === key ? " active" : ""}`}
                onClick={() => changeView({ tab: "clipboard", filter: key })}
              >
                {label}
                <span className="chip-count">
                  {(overview?.counts[key] ?? 0).toLocaleString()}
                </span>
              </button>
            ))}
          </nav>
          ) : null}
        </div>
        <div className="toolbar-end">
          <div className="hints">
            <kbd>←</kbd>
            <kbd>→</kbd> 选择
            <kbd>↵</kbd> {view.tab === "translation" ? "粘贴译文" : "粘贴"}
            <kbd>{primaryKeycap()}</kbd>
            <kbd>T</kbd> 翻译
            {query ? (
              <>
                <kbd>{primaryKeycap()}</kbd>
                <kbd>⌫</kbd> 删除
              </>
            ) : (
              <>
                <kbd>⌫</kbd> 删除
              </>
            )}
            <kbd>tab</kbd> 切换
            <kbd>esc</kbd> {query ? "清空搜索" : "关闭"}
          </div>
          {overview?.storageWarning ? (
            <button
              type="button"
              className="storage-warning"
              title="占用空间较大，点击选择要清理的记录"
              onClick={(event) => openMenu(event, "clean")}
            >
              <WarningIcon />
              已占用 {overview.storageWarning}，清理
            </button>
          ) : null}
          <button
            type="button"
            className="menu-button"
            title="显示范围、存储空间、清理记录等"
            onClick={(event) => openMenu(event, "settings")}
          >
            {/* 搜索时不受显示范围限制，不显示它免得误会 */}
            {overview && !list.search ? PERIOD_LABEL[overview.period] : null}
            <MoreIcon />
          </button>
        </div>
      </header>

      <main ref={listRef} className="list" onWheel={onWheel}>
        {count === 0 ? (
          <Empty
            tab={list.view.tab}
            overview={overview}
            search={list.search}
          />
        ) : (
          <div
            className="track"
            style={{ width: stripWidth(count) }}
          >
            {list.items.slice(start, end).map((item, offset) => {
              const index = start + offset;
              const props = {
                style: { left: cardLeft(index) },
                terms,
                selected: index === selected,
                onSelect: () => setSelected(index),
                onCopy: () => void paste(item, false),
                onDelete: () => void remove(item, searchRef.current),
              };
              return item.kind === "translation" ? (
                <TranslationCard
                  key={item.id}
                  {...props}
                  item={item}
                  onOpen={() => void translate(item)}
                />
              ) : (
                <Card
                  key={item.id}
                  {...props}
                  item={item}
                  onTranslate={() => void translate(item)}
                />
              );
            })}
          </div>
        )}
      </main>
    </div>
  );
}
