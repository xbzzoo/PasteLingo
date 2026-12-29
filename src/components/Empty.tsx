import type { Overview, Tab } from "../api";
import { PERIOD_LABEL } from "../itemType";

/** 列表为空时说明原因 */
export function Empty(props: {
  tab: Tab;
  overview: Overview | null;
  search: string;
}) {
  const { tab, overview, search } = props;
  if (!overview) return null;

  if (tab === "translation") {
    if (search) {
      return <div className="empty">没有找到「{search.trim()}」</div>;
    }
    return (
      <div className="empty">
        {overview.period === "all"
          ? "还没有翻译记录"
          : `${PERIOD_LABEL[overview.period]}没有翻译记录`}
        <small>截图翻译、输入翻译，或翻译剪贴板里的记录，都会出现在这里</small>
      </div>
    );
  }

  if (search) {
    return overview.counts.all > 0 ? (
      <div className="empty">这个类型下没有匹配的记录</div>
    ) : (
      <div className="empty">
        没有找到「{search.trim()}」
        <small>图片不参与搜索</small>
      </div>
    );
  }
  if (overview.counts.all > 0) {
    return <div className="empty">这个类型下还没有记录</div>;
  }
  if (overview.period === "all") {
    return <div className="empty">还没有记录，复制点什么试试</div>;
  }
  return (
    <div className="empty">
      {PERIOD_LABEL[overview.period]}没有记录
      <small>点右上角可以切换到更长的时间范围</small>
    </div>
  );
}
