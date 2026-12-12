import assert from "node:assert/strict";
import {
  folderIdFor,
  projectFolder,
  searchDocuments,
} from "../cloud/vendor/search.js";
import { documentAdapter } from "../cloud/vendor/providers.js";
import { endpoints } from "../cloud/vendor/oauth.js";

const server = {
  provider: "google",
  url: new URL(endpoints.google.resource),
  token: "fixture",
  tools: {},
};
const id = folderIdFor(
  "google",
  "https://drive.google.com/drive/u/1/folders/F1?key=discard",
);
assert.equal(id, "F1");
for (const value of [
  "root",
  "https://example.com/drive/folders/F1",
  "https://docs.google.com/document/d/example",
]) {
  assert.throws(() => folderIdFor("google", value));
}
const mime = "application/vnd.google-apps.";
const file = {
  id: "googleID",
  parents: [id],
  mimeType: mime + "document",
  name: "雾港",
};
const others = [
  { ...file, id: "moved", parents: ["other"] },
  { ...file, id: "shortcut", mimeType: mime + "shortcut" },
  { ...file, id: "removed", trashed: true },
];
const signal = AbortSignal.timeout(15000);
let incomplete = false;
globalThis.fetch = async (resource, options) => {
  const url = new URL(resource);
  assert.equal(url.origin, "https://www.googleapis.com");
  assert.equal(options.headers.authorization, "Bearer fixture");
  assert.equal(options.redirect, "error");
  if (url.pathname === "/drive/v3/files/F1")
    return Response.json({ id, name: "作品", mimeType: mime + "folder" });
  if (url.pathname === "/drive/v3/files") {
    assert.match(url.searchParams.get("q"), /^'F1' in parents/);
    return Response.json(
      url.searchParams.get("pageToken") === "next"
        ? { files: [file] }
        : {
            files: others,
            nextPageToken: "next",
            incompleteSearch: incomplete,
          },
    );
  }
  const found = [file, ...others].find(
    (f) => url.pathname === "/drive/v3/files/" + f.id,
  );
  assert.ok(found);
  return Response.json(found);
};
assert.deepEqual((await searchDocuments(server, "雾港", signal, id)).matches, [
  { documentId: file.id, title: "雾港" },
]);
await projectFolder(server, id, signal, file.id);
for (const other of others)
  await assert.rejects(
    projectFolder(server, id, signal, other.id),
    /不在项目文件夹/,
  );
await assert.rejects(
  projectFolder({ ...server, oauth: { driveSearch: false } }, id, signal),
  /元数据/,
);
incomplete = true;
await assert.rejects(projectFolder(server, id, signal), /不完整/);

let text = "旧稿";
const google = documentAdapter(
  server,
  async (name, a) => {
    assert.equal(a.documentId, file.id);
    if (name === "read_doc") {
      const body = {
        content: [
          {
            endIndex: text.length + 2,
            paragraph: { elements: [{ textRun: { content: text + "\n" } }] },
          },
        ],
      };
      return {
        documentId: file.id,
        revisionId: "rev",
        body,
        tabs: [{ documentTab: { body } }],
      };
    }
    assert.equal(name, "update_doc");
    assert.equal(a.writeControl.requiredRevisionId, "rev");
    assert.equal(a.requests[0].deleteContentRange.range.endIndex, 3);
    text = a.requests.at(-1).insertText.text;
  },
  file.id,
);
await google.write(await google.read(), "新稿");
assert.equal((await google.read()).text, "新稿");
console.log("Google Drive folder checks and Docs revision write OK");
