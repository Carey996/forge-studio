mod support;
use forge_studio::{cloud::Cloud, desktop::handle};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Stdio},
};
use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
    cloud: Cloud,
    node: Child,
    url: String,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.node.kill();
        let _ = self.node.wait();
    }
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        support::seed(&dir.path().join("books")).unwrap();
        let mut node = Command::new("node")
            .arg("tests/mock-docs.mjs")
            .arg(dir.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut url = String::new();
        BufReader::new(node.stdout.take().unwrap())
            .read_line(&mut url)
            .unwrap();
        let cloud = Cloud::new(
            dir.path().join("books"),
            dir.path().join("private/documents.json"),
        );
        let mut f = Self {
            dir,
            node,
            cloud,
            url: url.trim().to_owned(),
        };
        f.connect("mcp");
        f
    }
    fn connect(&mut self, provider: &str) {
        let data=self.cloud.run(json!({"action":"config","config":{"operation":"save","name":provider,"provider":provider,"url":self.url,"token":"test-only"}})).unwrap();
        assert!(!data.to_string().contains("test-only"));
        assert!(!data.to_string().contains(&self.url));
        assert_eq!(
            fs::metadata(self.dir.path().join("private/documents.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        self.cloud
            .run(json!({"action":"config","config":{"operation":"test","name":provider}}))
            .unwrap();
    }
    fn gui(&self, a: Value) -> Value {
        handle(&self.dir.path().join("books"), &a).unwrap()
    }
    fn remote(&self, text: &str) {
        fs::write(self.dir.path().join("remote"), text).unwrap()
    }
    fn request(&mut self, a: &Value, action: &str, p: &Value) -> anyhow::Result<Value> {
        let mut req = a.clone();
        req["action"] = json!(action);
        req["token"] = p["token"].clone();
        self.cloud.run(req)
    }
    fn preview(&mut self, a: &Value) -> Value {
        self.request(a, "preview", &Value::Null).unwrap()
    }
}
fn target() -> Value {
    json!({"book":1,"chapter":5,"epoch":1,"target":"body","document":"test","server":"mcp"})
}

#[test]
fn guarded_roundtrip() {
    let mut f = Fixture::new();
    let mut a = target();
    let p = f.preview(&a);
    assert_eq!(p["actions"], json!(["push"]));
    f.request(&a, "push", &p).unwrap();
    let s = f.gui(json!({"op":"load"}));
    assert_eq!(s["links"]["body:5"]["document"], "test");
    assert_eq!(f.preview(&a)["state"], "same");
    f.remote("新内容");
    let p = f.preview(&a);
    assert_eq!(p["state"], "remote");
    f.remote("网络往返期间又改了");
    assert!(f.request(&a, "pull", &p).is_err());
    assert_eq!(f.gui(json!({"op":"load"}))["epoch"], 1);
    let p = f.preview(&a);
    f.request(&a, "pull", &p).unwrap();
    let s = f.gui(json!({"op":"load"}));
    assert_eq!(s["draft"]["body"], "网络往返期间又改了");
    assert_eq!(s["versions"].as_array().unwrap().len(), 2);
    assert_eq!(s["post"], json!([]));
    a["at"] = s["links"]["body:5"]["at"].clone();
    a["epoch"] = json!(2);
    f.request(&a, "unlink", &Value::Null).unwrap();
    assert_eq!(f.gui(json!({"op":"load"}))["links"], json!({}));
}
#[test]
fn conflict_requires_confirmation_and_local_change_invalidates_preview() {
    let mut f = Fixture::new();
    let mut a = target();
    f.remote("另一端");
    let p = f.preview(&a);
    assert_eq!(p["state"], "conflict");
    assert!(f.request(&a, "push", &p).is_err());
    let p = f.preview(&a);
    assert!(f.request(&a, "pull", &p).is_err());
    let p = f.preview(&a);
    a["resolve"] = json!(true);
    f.gui(
        json!({"op":"save","chapter":5,"title":"新标题","body":"本地新稿","outline":"","epoch":1}),
    );
    assert!(f.request(&a, "pull", &p).is_err());
    a["epoch"] = json!(2);
    let p = f.preview(&a);
    f.request(&a, "pull", &p).unwrap();
    assert_eq!(f.gui(json!({"op":"load"}))["draft"]["body"], "另一端");
}
#[test]
fn references_are_versioned_separately() {
    let mut f = Fixture::new();
    let mut a = target();
    a["target"] = json!("plan");
    f.remote("从海港出发");
    let p = f.preview(&a);
    f.request(&a, "pull", &p).unwrap();
    let s = f.gui(json!({"op":"load"}));
    assert_eq!(s["plan"], "从海港出发");
    assert_eq!(s["versions"].as_array().unwrap().len(), 1);
    let old = f.gui(json!({"op":"reference","index":0,"epoch":2}));
    assert_eq!(old["plan"], "");
    a["epoch"] = json!(2);
    a["target"] = json!("lore");
    a["document"] = json!("lore");
    a["resolve"] = json!(true);
    f.remote("这是新设定");
    let p = f.preview(&a);
    f.request(&a, "pull", &p).unwrap();
    let old = f.gui(json!({"op":"reference","index":1,"epoch":3}));
    assert_eq!(old["plan"], "从海港出发");
    assert_eq!(old["lore"], s["lore"]);
}
fn bind_tencent() -> Value {
    json!({"book":1,"server":"tencent","action":"bind-folder","confirmed":true,"folderId":"https://docs.qq.com/desktop/mydoc/folder/F1?secret=discard"})
}

#[test]
fn tencent_create_and_search() {
    let mut f = Fixture::new();
    f.connect("tencent");
    let mut a = target();
    a["server"] = json!("tencent");
    a["document"] = json!("");
    let search = json!({"book":1,"action":"search","server":"tencent","query":""});
    assert!(f.cloud.run(search.clone()).is_err());
    let folders = f
        .cloud
        .run(json!({"book":1,"action":"list-folders","server":"tencent"}))
        .unwrap();
    assert_eq!(
        folders["folders"],
        json!([{"id":"F1","title":"代号：三国"}])
    );
    assert!(
        f.cloud
            .run(json!({"book":1,"action":"bind-folder","server":"tencent","folderId":"F1"}))
            .is_err()
    );
    f.cloud.run(bind_tencent()).unwrap();
    let b = f.gui(json!({"op":"load"}));
    assert_eq!(b["cloudFolder"]["id"], "F1");
    assert!(f.cloud.run(search.clone()).is_err());
    a["binding"] = b["cloudFolder"]["binding"].clone();
    assert!(!b.to_string().contains("secret="));
    assert_eq!(b["epoch"], 1);
    assert!(f.cloud.run(bind_tencent()).is_err());
    let r = f
        .cloud
        .run(json!({"book":1,"action":"search","server":"tencent","query":"雾港","binding":a["binding"]}))
        .unwrap();
    assert_eq!(r["matches"].as_array().unwrap().len(), 1);
    assert_eq!(r["matches"][0]["documentId"], "newDoc");
    let p = f.preview(&a);
    assert_eq!(p["actions"], json!(["copy"]));
    f.request(&a, "copy", &p).unwrap();
    a["document"] = json!("https://docs.qq.com/doc/newDoc?secret=discard");
    assert_eq!(f.preview(&a)["state"], "same");
    let s = f.gui(json!({"op":"load"}));
    assert_eq!(s["links"]["body:5"]["document"], "newDoc");
    let p = f.preview(&a);
    let unbind = json!({"book":1,"action":"unbind-folder","confirmed":true,"binding":b["cloudFolder"]["binding"]});
    f.cloud.run(unbind.clone()).unwrap();
    assert!(f.cloud.run(search).is_err());
    f.cloud.run(bind_tencent()).unwrap();
    assert!(f.cloud.run(unbind).is_err());
    assert!(f.request(&a, "link", &p).is_err());
    assert_eq!(f.gui(json!({"op":"load"}))["links"], json!({}));
}
#[test]
fn folder_scope_is_per_book_and_checked_before_read_and_write() {
    let mut f = Fixture::new();
    f.connect("tencent");
    f.cloud.run(bind_tencent()).unwrap();
    let other = f.gui(json!({"op":"create","name":"第二本","lore":""}));
    assert!(other["cloudFolder"].is_null());
    assert!(f.cloud.run(json!({"action":"search","server":"tencent","book":other["book"],"query":"","snapshot":{"folder":{"id":"F1"}}})).is_err());
    let mut a = target();
    a["binding"] = f.gui(json!({"op":"load","book":1}))["cloudFolder"]["binding"].clone();
    assert!(f.request(&a, "preview", &Value::Null).is_err());
    a["server"] = json!("tencent");
    for doc in ["outside", "shortcut"] {
        a["document"] = json!(doc);
        assert!(
            f.request(&a, "preview", &Value::Null)
                .unwrap_err()
                .to_string()
                .contains("不在项目文件夹")
        );
    }
    assert!(!f.dir.path().join("remote.reads").exists());
    a["document"] = json!("");
    fs::write(f.dir.path().join("remote.noParent"), "").unwrap();
    assert!(f.request(&a, "preview", &Value::Null).is_err());
    fs::remove_file(f.dir.path().join("remote.noParent")).unwrap();
    a["document"] = json!("newDoc");
    let p = f.preview(&a);
    fs::write(f.dir.path().join("remote.moved"), "").unwrap();
    assert!(f.request(&a, "copy", &p).is_err());
    assert_eq!(fs::read_to_string(f.dir.path().join("remote")).unwrap(), "");
    assert!(f.request(&a, "preview", &Value::Null).is_err());
}
#[test]
fn readback_mismatch_never_updates_link() {
    let mut f = Fixture::new();
    let mut a = target();
    a["document"] = json!("mismatch");
    let p = f.preview(&a);
    assert!(f.request(&a, "push", &p).is_err());
    assert_eq!(f.gui(json!({"op":"load"}))["links"], json!({}));
}
#[test]
fn notion_requires_child_pages_and_google_requires_official_drive() {
    let mut f = Fixture::new();
    f.connect("google");
    assert!(f.cloud.run(json!({"action":"bind-folder","confirmed":true,"book":1,"server":"google","folderId":"DriveID"})).unwrap_err().to_string().contains("Drive"));
    f.connect("notion");
    f.cloud.run(json!({"action":"bind-folder","confirmed":true,"book":1,"server":"notion","folderId":"a".repeat(32)})).unwrap();
    let mut a = target();
    a["binding"] = f.gui(json!({"op":"load"}))["cloudFolder"]["binding"].clone();
    a["server"] = json!("notion");
    a["document"] = json!("b".repeat(32));
    assert!(f.request(&a, "preview", &Value::Null).is_err());
    a["document"] = json!("https://www.notion.so/Title-0123456789abcdef0123456789abcdef");
    let p = f.preview(&a);
    f.request(&a, "push", &p).unwrap();
    assert_eq!(f.preview(&a)["state"], "same");
}
#[test]
fn material_sync_checks_revision_and_preserves_history() {
    for kind in ["参考资料", "创作策划", "调研资料"] {
        check_material_sync(kind);
    }
}

fn check_material_sync(kind: &str) {
    let mut f = Fixture::new();
    f.gui(json!({"op":"save_material","epoch":1,"kind":kind,"title":"钟表史","body":"本地手稿"}));
    let mut req = target();
    req["target"] = json!("material:1");
    req["revision"] = json!(1);
    let p = f.preview(&req);
    f.request(&req, "push", &p).unwrap();
    f.remote("云端手稿");
    let p = f.preview(&req);
    f.request(&req, "pull", &p).unwrap();
    let state = f.gui(json!({"op":"load"}));
    assert_eq!(state["materials"][0]["revision"], 2);
    assert_eq!(state["materials"][0]["kind"], kind);
    assert_eq!(state["materials"][0]["shared"], false);
    assert_eq!(state["links"]["material:1"]["document"], "test");
    assert_eq!(
        f.gui(json!({"op":"material","epoch":1,"id":1}))["body"],
        "云端手稿"
    );
    assert_eq!(
        f.gui(json!({"op":"material","epoch":1,"id":1,"version":1}))["body"],
        "本地手稿"
    );
    assert!(f.request(&req, "preview", &Value::Null).is_err());
}
