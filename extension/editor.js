// Self-contained so Chrome can inject this function into only the user-selected tab.
async function editDraft(packet, fill) {
  const qidian = packet.platform === "qidian";
  if (
    qidian
      ? location.origin !== "https://write.qq.com" ||
        !location.pathname.startsWith("/portal/")
      : location.origin !== "https://fanqienovel.com" ||
        !location.pathname.startsWith("/main/writer/")
  )
    return "不是目标作家后台";
  const visible = (el) =>
    el.getClientRects().length && !el.disabled && !el.readOnly;
  const fields = [
    ...document.querySelectorAll(
      "input:not([type]),input[type=text],input[type=number],textarea",
    ),
  ].filter(visible);
  const titles = fields.filter((el) => /标题|章名/.test(el.placeholder));
  const numbers = fields.filter((el) =>
    /章号|章节序号|第几章/.test(el.placeholder),
  );
  const bodies = [
    ...document.querySelectorAll("[contenteditable=true],textarea"),
  ].filter(
    (el) => visible(el) && !titles.includes(el) && !numbers.includes(el),
  );
  if (titles.length !== 1 || bodies.length !== 1 || numbers.length > 1)
    return "无法唯一识别标题和正文，请用叙炉的单独复制功能。";
  const [title] = titles,
    [body] = bodies,
    [number] = numbers;
  const read = (el) => ("value" in el ? el.value : el.innerText);
  const lines = (s) =>
    s
      .replace(/\r\n?/g, "\n")
      .split("\n")
      .filter((l) => l.trim() !== "");
  const expected = lines(packet.body);
  if (number?.value && Number(number.value) !== packet.chapter)
    return "页面章号不一致，已停止";
  if (fill) {
    if (read(title).trim() || read(body).trim())
      return "当前页已有内容，未覆盖。请改用核对。";
    if (
      !expected.length ||
      (title.maxLength > 0 && packet.title.length > title.maxLength)
    )
      return "正文为空或标题过长";
    function insert(el, text) {
      el.focus();
      if ("value" in el) {
        Object.getOwnPropertyDescriptor(
          Object.getPrototypeOf(el),
          "value",
        ).set.call(el, text);
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      } else {
        document.execCommand("insertText", false, text);
      }
    }
    if (number && !number.value) insert(number, String(packet.chapter));
    insert(title, packet.title);
    if (!body.isConnected || read(body).trim())
      return "编辑器已变化，停止写入，请检查页面";
    insert(body, expected.join("\n"));
    await new Promise((resolve) => setTimeout(resolve, 300));
  }
  if (!body.isConnected || !title.isConnected) return "页面已刷新，请重新核对";
  if (read(title) !== packet.title) return "标题不一致，请检查";
  const actual = lines(read(body));
  for (let i = 0; i < Math.max(actual.length, expected.length); i++) {
    if (actual[i] !== expected[i])
      return "第 " + (i + 1) + " 段不一致，请检查平台文字和排版";
  }
  return "页面标题与正文相符（忽略空行）。请另核对作品、章号和保存状态。";
}
