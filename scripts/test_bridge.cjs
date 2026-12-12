const { JSDOM } = require("jsdom");
const { Client } = require("@modelcontextprotocol/sdk/client/index.js");
const {
  StdioClientTransport,
} = require("@modelcontextprotocol/sdk/client/stdio.js");
const assert = require("node:assert/strict");
const fs = require("node:fs"),
  os = require("node:os"),
  path = require("node:path");
const src = fs.readFileSync("extension/editor.js", "utf8");
async function test() {
  for (const [platform, url] of [
    ["qidian", "https://write.qq.com/portal/create"],
    ["fanqie", "https://fanqienovel.com/main/writer/editor"],
  ]) {
    const dom = new JSDOM(
      '<input placeholder="章节标题"><textarea></textarea>',
      { url, runScripts: "outside-only" },
    );
    const w = dom.window;
    w.HTMLElement.prototype.getClientRects = () => [1];
    const run = w.eval("(" + src + ")");
    const packet = {
      title: "海港",
      body: "第一段\n\n第二段",
      chapter: 2,
      platform,
    };
    assert.match(await run(packet, true), /相符/);
    assert.match(await run(packet, true), /未覆盖/);
    w.document.querySelector("textarea").value = "第一段\n缺失";
    assert.match(await run(packet, false), /第 2 段不一致/);
    w.document.body.appendChild(w.document.createElement("textarea"));
    assert.match(await run(packet, true), /无法唯一识别/);
    dom.window.close();
  }
  console.log("Both platform DOM fixtures OK");
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "forge-sdk-"));
  const client = new Client({ name: "forge-test", version: "1.0" });
  try {
    require("node:child_process").execFileSync(
      path.resolve("target", process.env.PROFILE || "debug", "examples", "seed_test_library"),
      [home],
    );
    await client.connect(
      new StdioClientTransport({
        command: path.resolve(
          "target",
          process.env.PROFILE || "debug",
          "forge-mcp",
        ),
        args: ["--role", "reviewer", "--home", home, "--book", "1"],
      }),
    );
    const list = await client.listTools();
    assert.deepEqual(
      list.tools.map((t) => t.name),
      ["books", "context", "materials", "search", "review"],
    );
    const docs = await client.callTool({
      name: "materials",
      arguments: { book: 1 },
    });
    assert.deepEqual(JSON.parse(docs.content[0].text).materials, []);
    const r = await client.callTool({
      name: "context",
      arguments: { book: 1, chapter: 5 },
    });
    assert.equal(JSON.parse(r.content[0].text).current.title, "无名的信");
    console.log("MCP SDK init/list/call OK");
  } finally {
    await client.close();
    fs.rmSync(home, { recursive: true, force: true });
  }
}
test().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
