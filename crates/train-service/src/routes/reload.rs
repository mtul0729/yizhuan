//! `POST /api/reload`：重新装载本地数据并返回新的数据摘要。

use axum::response::Response;

use super::{Ctx, api_error, error_response};
use crate::dto::DataInfo;
use crate::http::{self, HttpError};

pub(crate) async fn handle(ctx: &Ctx<'_>) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    match ctx.state.reload().await {
        Ok(data) => http::ok(&DataInfo::from_timetable(
            &ctx.state.options,
            &data.timetable,
        )),
        Err(error) => error_response(error, "reload"),
    }
}
