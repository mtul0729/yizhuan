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
    let data = ctx.state.ensure_data().await?;
    let options = &ctx.state.options;
    let timetable = &data.timetable;
    let settings = tokio::fs::read_to_string(&options.settings_path)
        .await
        .unwrap_or_default();
    Ok(Bootstrap {
        data: DataInfo::from_timetable(options, timetable),
        capabilities: Capabilities {
            can_network: true,
            can_update: true,
            can_open_folder: false,
            can_import_file: true,
            platform: "server",
            can_online: true,
            can_account: http::local_request(ctx.peer),
        },
        settings,
    })
}
