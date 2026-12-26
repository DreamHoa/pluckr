// 一段文字的一次翻译：记着每家翻出来的结果，同一家不问第二次。
// 「一次一家」里来回点卡片（A → B → A）、分离成独立窗口，都从这里拿，不重复发请求。浏览器和 Node 测试共用，不碰 window。

/** text = 要翻的文字；send(服务, progress) → { out 译文, cut 没翻完就停了（没有就不写） }（真正发请求的，失败就抛 Error）；能边收边出的服务每收到一段调一次
 *  progress(到目前为止的译文)；known = 已经翻好的 { 服务 id: { out, cut } }（分离成独立窗口时从面板带过来的）。
 *  返回 { text, results 已翻好的（同 known 的形状）, ask(服务) → Promise<{ out, cut } | { error }>,
 *  partial 正在翻的那几家到目前为止的译文 { 服务 id: 文字 }, onPartial 每来一段调一次 (服务 id, 文字)（要显示的人自己填） }：
 *  翻好的直接给，正在翻的等同一个请求；出错的不留，再问一次就重发 */
export function createJob(text, send, known = {}) {
  const results = { ...known };
  const asking = {};
  const job = {
    text,
    results,
    partial: {},
    onPartial: null,
    ask(s) {
      if (results[s.id]) return Promise.resolve(results[s.id]);
      const progress = (soFar) => {
        job.partial[s.id] = soFar;
        job.onPartial?.(s.id, soFar);
      };
      asking[s.id] ??= Promise.resolve()
        .then(() => send(s, progress))
        .then(
          (r) => (results[s.id] = r),
          (e) => ({ error: e.message }),
        )
        .finally(() => {
          delete asking[s.id];
          delete job.partial[s.id];
        });
      return asking[s.id];
    },
  };
  return job;
}
