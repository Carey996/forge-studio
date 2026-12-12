// Long-lived adapter for OAuth callbacks. Book data and version numbers are supplied by Rust.
import fs from "node:fs";
import { createInterface } from "node:readline";
import { createHash, randomUUID } from "node:crypto";
import { createDocumentSettings } from "./vendor/settings.js";
import {
  documentServers,
  listDocumentTools,
  withDocumentMcp,
} from "./vendor/mcp.js";
import {
  documentAdapter,
  resolveDocumentId,
  notionTools,
} from "./vendor/providers.js";
import {
  tencentCapabilities,
  tencentEditPlan,
  tencentResult,
} from "./vendor/tencent.js";
import {
  searchDocuments,
  listTencentFolders,
  folderIdFor,
  projectFolder,
} from "./vendor/search.js";

const hash = (data) =>
  createHash("sha256").update(JSON.stringify(data)).digest("hex");
const clean = (text) => text.replace(/\r\n?/g, "\n").trimEnd();
const servers = documentServers();
const settings = createDocumentSettings({ fs, file: process.argv[2], servers });
let pending;

function comparison(local, remote, base) {
  if (local === remote) return "same";
  if (!base) return !remote ? "local" : !local ? "remote" : "conflict";
  if (hash(remote) === base) return "local";
  if (hash(local) === base) return "remote";
  return "conflict";
}

async function dispatch(a) {
  const { action, snapshot } = a;
  if (action === "services") return settings.view();
  if (action === "config") {
    pending = null;
    return settings.configure(a.config);
  }
  const server = servers.get(a.server);
  if (!server) throw Error("请先添加或选择服务");
  const timeout = AbortSignal.timeout(60000);
  const { provider, name } = server;
  const tencent = provider === "tencent";
  const endpoint = hash([name, provider, server.url.href, server.tools]);
  if (action === "list-folders") return listTencentFolders(server, timeout);
  if (action === "bind-folder") {
    const id = folderIdFor(provider, a.folderId);
    const { title, rows } = await projectFolder(server, id, timeout);
    pending = null;
    return {
      folder: {
        server: name,
        provider,
        endpoint,
        id,
        title,
        binding: randomUUID(),
      },
      count: rows.length,
    };
  }
  // The Rust host supplies the binding from this book, never from a pasted URL.
  const folder = snapshot.folder;
  if (folder) {
    if (
      folder.server !== name ||
      folder.provider !== provider ||
      folder.endpoint !== endpoint
    )
      throw Error("文档服务与作品文件夹不符，请核对账号配置或重新绑定。");
  } else if (provider !== "mcp" || action === "search") {
    throw Error("请先绑定本书的云端文件夹");
  }
  if (action === "search")
    return searchDocuments(server, a.query, timeout, folder.id);
  const id =
    !a.document && tencent
      ? null
      : provider === "notion"
        ? folderIdFor(provider, a.document)
        : resolveDocumentId(provider, a.document);
  const prior = snapshot.link;
  const base =
    prior && id && prior.document === id && prior.endpoint === endpoint
      ? prior.base
      : null;
  const local = clean(snapshot.text);
  const expected = pending;
  pending = null;
  const key = hash([snapshot, endpoint, id]);
  const stale = "预览已过期或两端有变化，请重新对照。";
  if (
    action !== "preview" &&
    (!expected ||
      expected.token !== a.token ||
      expected.key !== key ||
      expected.expires < Date.now() ||
      !expected.actions.includes(action))
  )
    throw Error(stale);
  return withDocumentMcp(server, timeout, async (call, list) => {
    let svc = server;
    let caps;
    if (provider === "notion") {
      const defs = new Map();
      svc = notionTools(server, await listDocumentTools(list, defs), defs);
    }
    if (tencent) {
      const defs = new Map();
      caps = tencentCapabilities(
        await listDocumentTools(list, defs),
        server.tools,
      );
      if (!defs.get(caps.create)?.properties?.parent_id) caps.create = null;
    }
    const verify = async (documentId) => {
      if (folder)
        await projectFolder(server, folder.id, timeout, documentId, {
          call,
          list,
          read: svc.tools.read,
        });
    };
    await verify(id);
    const doc = id && documentAdapter(svc, call, id);
    const remote = doc ? await doc.read() : { text: "" };
    const cloud = clean(remote.text);
    const state = comparison(local, cloud, base);
    const actions = [];
    let edit;
    if (state === "same" && id) actions.push("link");
    if ((state === "remote" || state === "conflict") && cloud)
      actions.push("pull");
    if (local && tencent && caps.create && state !== "same")
      actions.push("copy");
    if (local && state === "local") {
      if (!tencent) actions.push("push");
      if (caps?.edit && id) {
        try {
          edit = await tencentEditPlan(call, id, cloud, local);
        } catch {
          /* A read-only permission may prevent locating the block. */
        }
        if (edit) actions.push("update");
      }
    }
    const revision = hash([remote, svc.tools, edit, caps?.create]);
    if (action === "preview") {
      if (!id && !actions.includes("copy"))
        throw Error("请先填写本地内容，并确认该服务支持在指定文件夹新建副本。");
      const token = randomUUID();
      pending = { token, key, revision, actions, expires: Date.now() + 600000 };
      return { token, local, cloud, document: id, state, actions };
    }
    if (revision !== expected.revision || !actions.includes(action))
      throw Error(stale);
    if (action === "pull" && state === "conflict" && a.resolve !== true)
      throw Error("请先确认保留旧版并拉取云端内容。");
    await verify(id);
    let linked = id;
    if (["push", "copy", "update"].includes(action)) {
      // Ask the owner to check the live manuscript after the network read.
      process.stdout.write(JSON.stringify({ recheck: true }) + "\n");
      const reply = await lines.next();
      if (reply.done || !JSON.parse(reply.value).current) throw Error(stale);
      try {
        if (action === "update")
          tencentResult(await call("smartcanvas.edit", edit));
        if (action === "copy") {
          const writer = documentAdapter(
            { ...svc, tools: { ...svc.tools, write: caps.create } },
            call,
            id || "new",
          );
          linked = await writer.write(remote, local, snapshot.title, folder.id);
        }
        if (action === "push") await doc.write(remote, local, snapshot.title);
        await verify(linked);
        const readback = await documentAdapter(svc, call, linked).read();
        if (clean(readback.text) !== local) throw Error("回读不一致");
      } catch (e) {
        throw Error(
          "写入结果未确认，请先核对云端文档 " +
            (linked || "") +
            "，勿直接重试。" +
            e.message,
        );
      }
    }
    const text = action === "pull" ? cloud : local;
    return {
      text,
      link: {
        name,
        provider,
        document: linked,
        binding: folder?.binding ?? null,
        endpoint,
        base: hash(text),
        at: Date.now(),
      },
    };
  });
}

const lines = createInterface({ input: process.stdin, crlfDelay: Infinity })[
  Symbol.asyncIterator
]();
for await (const line of lines) {
  try {
    process.stdout.write(
      JSON.stringify({ data: await dispatch(JSON.parse(line)) }) + "\n",
    );
  } catch (e) {
    process.stdout.write(JSON.stringify({ error: e.message }) + "\n");
  }
}
settings.dispose();
