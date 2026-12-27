use crate::{report::Filter, store::Theme};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    v: u32,
    #[serde(rename = "type")]
    kind: String,
    id: u64,
    method: String,
    params: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Preferences {
    pub theme: Theme,
    pub auto_refresh: bool,
}

pub enum Command {
    Hello,
    Bootstrap,
    Refresh,
    Overview,
    Usage(Filter),
    Update(Preferences),
    ResetPaths,
    ChooseHome,
    ChooseCli,
    Test(bool),
}

pub fn request(line: &str) -> (u64, Result<Command, &'static str>) {
    let Ok(e) = serde_json::from_str::<Envelope>(line) else {
        return (0, Err("请求格式错误"));
    };
    if e.id == 0 || e.id > 9007199254740991 {
        return (0, Err("编号无效"));
    }
    if e.v != 1 || e.kind != "request" {
        return (e.id, Err("协议版本或类型不兼容"));
    }
    let params = e.params;
    let invalid = "请求参数无效";
    let empty = params == json!({});
    let command = match e.method.as_str() {
        "hello" if empty => Ok(Command::Hello),
        "bootstrap" if empty => Ok(Command::Bootstrap),
        "refresh" if empty => Ok(Command::Refresh),
        "overview" if empty => Ok(Command::Overview),
        "getLocalUsage" => serde_json::from_value::<Filter>(params)
            .ok()
            .filter(Filter::valid)
            .map(Command::Usage)
            .ok_or(invalid),
        "updateSettings" => serde_json::from_value(params)
            .map(Command::Update)
            .map_err(|_| invalid),
        "resetPaths" if empty => Ok(Command::ResetPaths),
        "ui.chooseFolder" if empty => Ok(Command::ChooseHome),
        "ui.chooseCodexFile" if empty => Ok(Command::ChooseCli),
        "testResult" => params.as_bool().map(Command::Test).ok_or(invalid),
        _ => Err("未知方法或参数无效"),
    };
    (e.id, command)
}

pub fn response(id: u64, result: Result<Value, &'static str>) -> Value {
    match result {
        Ok(v) => json!({"v":1,"type":"response","id":id,"result":v}),
        Err(message) => {
            json!({"v":1,"type":"response","id":id,"error":{"code":"RequestFailed","message":message}})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn golden_and_rejections() {
        let mut e = json!({"v":1,"type":"request","id":42,"method":"hello","params":{}});
        assert!(matches!(request(&e.to_string()), (42, Ok(Command::Hello))));
        assert_eq!(
            response(42, Ok(json!(true))),
            json!({"v":1,"type":"response","id":42,"result":true})
        );
        e["v"] = json!(2);
        assert!(request(&e.to_string()).1.is_err());
        e["v"] = json!(1);
        for method in [
            "consume",
            "exec",
            "getLocalUsage",
            "ui.chooseFolder",
            "updateSettings",
        ] {
            e["method"] = json!(method);
            e["params"] = json!({"days":30,"path":"arbitrary"});
            assert!(request(&e.to_string()).1.is_err());
        }
    }
}
