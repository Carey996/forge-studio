import http from "node:http";
import fs from "node:fs";
const path = process.argv[2] + "/remote";
const put = (text) => fs.writeFileSync(path, text);
put("");
const server = http.createServer(async (req, res) => {
  const data = [];
  for await (const chunk of req) data.push(chunk);
  const { id, method, params } = JSON.parse(Buffer.concat(data));
  if (req.headers.authorization !== "Bearer test-only") {
    res.writeHead(401).end();
    return;
  }
  if (!id) {
    res.writeHead(202).end();
    return;
  }
  let result;
  if (method === "initialize")
    result = { protocolVersion: "2025-06-18", capabilities: { tools: {} } };
  if (method === "tools/list")
    result = {
      tools: [
        "read_document",
        "write_document",
        "manage.query_folder_meta",
        "manage.folder_list",
        "get_content",
        "create_smartcanvas_by_markdown",
        "notion-fetch",
        "notion-update-page",
        "read_doc",
        "update_doc",
      ].map((name) => ({
        name,
        inputSchema: {
          properties:
            name.startsWith("create_") && !fs.existsSync(path + ".noParent")
              ? { parent_id: { type: "string" } }
              : {},
        },
      })),
    };
  if (method === "tools/call") {
    const { name, arguments: a } = params;
    const text = fs.readFileSync(path, "utf8");
    let v = {};
    switch (name) {
      case "read_document":
        v = { text, version: "v1" };
        break;
      case "write_document":
        if (a.expectedVersion === "v1")
          put(a.id === "mismatch" ? "bad" : a.text);
        break;
      case "get_content":
        fs.appendFileSync(path + ".reads", a.file_id + "\n");
        v = { content: text };
        break;
      case "create_smartcanvas_by_markdown":
        if (a.parent_id !== "F1") {
          v = { success: false };
          break;
        }
        put(a.markdown);
        v = { file_id: "newDoc" };
        break;
      case "manage.query_folder_meta":
        v = { folder: { id: "F1", title: "代号：三国" } };
        break;
      case "manage.folder_list":
        v = {
          finish: true,
          list: !a.folder_id
            ? [
                { id: "F1", title: "代号：三国", is_folder: true },
                { id: "shortcut", is_folder: true, is_link: true },
                { id: "newDoc", title: "雾港" },
              ]
            : a.folder_id === "F1" &&
                a.max_depth === 5 &&
                !fs.existsSync(path + ".moved")
              ? [
                  { id: "sub", parent_id: "F1", is_folder: true },
                  {
                    id: "newDoc",
                    parent_id: "sub",
                    title: "雾港",
                    ext: "smartcanvas",
                  },
                  {
                    id: "outside",
                    parent_id: "other",
                    title: "雾港",
                    ext: "doc",
                  },
                  {
                    id: "shortcut",
                    parent_id: "F1",
                    is_link: true,
                    title: "雾港",
                    ext: "doc",
                  },
                ]
              : [],
        };
        break;
      case "notion-fetch":
        v =
          a.id === "a".repeat(32)
            ? {
                title: "项目",
                markdown:
                  '<page url="https://www.notion.so/Title-0123456789abcdef0123456789abcdef">chapter</page>\n[external](https://www.notion.so/Title-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb)',
              }
            : { markdown: text };
        break;
      case "notion-update-page":
        if (a.command === "insert_content") put(a.content);
        break;
      case "read_doc":
        v = {
          documentId: a.documentId,
          revisionId: "rev",
          body: {
            content: [
              {
                endIndex: text.length + 2,
                paragraph: {
                  elements: [{ textRun: { content: text + "\n" } }],
                },
              },
            ],
          },
        };
        break;
      case "update_doc":
        if (a.writeControl.requiredRevisionId === "rev")
          put(a.requests.at(-1).insertText.text);
        break;
      default:
        throw Error(name);
    }
    result = { structuredContent: v };
  }
  res.setHeader("Content-Type", "application/json");
  res.end(JSON.stringify({ jsonrpc: "2.0", id, result }));
});
server.listen(0, "127.0.0.1", () =>
  console.log("http://127.0.0.1:" + server.address().port),
);
