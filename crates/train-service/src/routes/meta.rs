//! `GET /api/meta`：返回时刻表摘要、路径与当前可用能力。

use axum::response::Response;

use super::{Ctx, error_response};
use crate::dto::{Bootstrap, Capabilities, DataInfo};
use crate::http;

pub(crate) async fn handle(ctx: &Ctx<'_>) -> Response {
    match build(ctx).await {
        Ok(body) => http::ok(&body),
        Err(error) => error_response(error, "meta"),
    }
}

async fn build(ctx: &Ctx<'_>) -> anyhow::Result<Bootstrap> {
    let options = &ctx.state.options;
    let settings = tokio::fs::read_to_string(&options.settings_path)
        .await
        .unwrap_or_default();
    let (data, data_error) = match ctx.state.ensure_data().await {
        Ok(data) => (DataInfo::from_timetable(options, &data.timetable), None),
        Err(error) => (
            DataInfo::empty(options),
            Some(format!(
                "尚未初始化时刻表数据，请到“数据更新/设置”配置数据源并更新。原始错误：{error:#}"
            )),
        ),
    };
    Ok(Bootstrap {
        data,
        capabilities: Capabilities {
            can_network: true,
            can_update: true,
            can_open_folder: false,
            can_import_file: true,
            platform: "server",
            can_online: ctx.state.online_active(),
            can_account: http::local_request(ctx.peer),
        },
        settings,
        data_error,
    })
}
