//! CLI 错误输出契约：agent 优先，脚本只看退出码与 `code`。

use std::process::ExitCode;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ErrorCode {
    InvalidArgs,
    CommandFailed,
}

impl ErrorCode {
    pub(crate) fn exit_code(self) -> ExitCode {
        match self {
            Self::InvalidArgs => ExitCode::from(2),
            Self::CommandFailed => ExitCode::FAILURE,
        }
    }
}

#[derive(Serialize)]
struct ErrorJson<'a> {
    ok: bool,
    code: ErrorCode,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<&'a str>,
}

pub(crate) fn report(code: ErrorCode, message: &str, usage: Option<&str>, json: bool) -> ExitCode {
    if json {
        let payload = ErrorJson {
            ok: false,
            code,
            message,
            usage,
        };
        match serde_json::to_string_pretty(&payload) {
            Ok(text) => println!("{text}"),
            Err(error) => eprintln!("错误：序列化错误输出失败：{error}"),
        }
    } else {
        eprintln!("错误：{message}");
        if let Some(usage) = usage {
            eprintln!("{usage}");
        }
    }
    code.exit_code()
}

pub(crate) fn env_json_enabled() -> bool {
    std::env::var("YIZHUAN_JSON")
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "y" | "yes" | "t" | "true" | "on" | "1"
            )
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_exit_codes_are_stable() {
        let json = |code| serde_json::to_value(code).unwrap();
        assert_eq!(json(ErrorCode::InvalidArgs), "invalid_args");
        assert_eq!(json(ErrorCode::CommandFailed), "command_failed");
        assert_eq!(ErrorCode::InvalidArgs.exit_code(), ExitCode::from(2));
        assert_eq!(ErrorCode::CommandFailed.exit_code(), ExitCode::FAILURE);
    }
}
