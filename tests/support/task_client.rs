use anyhow::Result;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
};

pub struct Client(pub Child, BufReader<ChildStdout>);
impl Client {
    pub fn spawn(home: &Path, exe: &Path, args: &[&str]) -> Result<Self> {
        let mut proc = Command::new(exe)
            .args(args)
            .env_clear()
            .env("HOME", home)
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let stdout = BufReader::new(proc.stdout.take().unwrap());
        Ok(Self(proc, stdout))
    }
    pub fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        writeln!(
            self.0.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","method":method,"params":params,"id":1})
        )?;
        let mut line = String::new();
        self.1.read_line(&mut line)?;
        Ok(serde_json::from_str::<Value>(&line)?["result"].take())
    }
    pub fn call(&mut self, name: &str, args: Value) -> Result<Value> {
        let r = self.rpc("tools/call", json!({"name":name,"arguments":args}))?;
        let text = r["content"][0]["text"].as_str().unwrap();
        anyhow::ensure!(r["isError"] == false, "{text}");
        Ok(serde_json::from_str(text)?)
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
