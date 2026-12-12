const byId = (id) => document.getElementById(id);
function packet() {
  const p = JSON.parse(byId("source").value);
  if (
    p.schema !== "forge.draft.v1" ||
    !["qidian", "fanqie"].includes(p.platform) ||
    !p.title ||
    !p.body ||
    !Number.isInteger(p.chapter)
  )
    throw Error("请输入叙炉草稿包");
  return p;
}
byId("source").oninput = () => {
  byId("result").textContent = "";
  try {
    const p = packet();
    byId("summary").textContent =
      (p.platform === "qidian" ? "起点" : "番茄") +
      " · 《" +
      p.name +
      "》 第" +
      p.chapter +
      "章 " +
      p.title +
      " · " +
      p.count +
      " 字 · v" +
      p.version;
  } catch {
    byId("summary").textContent = "请粘贴完整的草稿包。";
  }
};
async function run(fill) {
  const out = byId("result");
  try {
    const p = packet();
    const hash = await crypto.subtle.digest(
      "SHA-256",
      new TextEncoder().encode(p.body),
    );
    if (
      [...new Uint8Array(hash)]
        .map((i) => i.toString(16).padStart(2, "0"))
        .join("") !== p.sha256
    )
      throw Error("正文已变化，请重新复制");
    const [tab] = await chrome.tabs.query({
      active: true,
      currentWindow: true,
    });
    if (!tab?.url) throw Error("请打开匹配的作者后台");
    const url = new URL(tab.url);
    if (
      url.origin !==
      (p.platform === "qidian"
        ? "https://write.qq.com"
        : "https://fanqienovel.com")
    )
      throw Error("请打开匹配的作者后台");
    const [response] = await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      func: editDraft,
      args: [p, fill],
    });
    out.textContent = response.result || "无法核对，请手动检查页面";
  } catch (e) {
    out.textContent = e.message;
  }
}
byId("fill").onclick = () => run(true);
byId("verify").onclick = () => run(false);
