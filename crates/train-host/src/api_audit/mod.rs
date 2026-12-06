//! 12306 与路路通上游接口巡检。
//!
//! 巡检同时做两件事：
//! 1. 运行生产解析器，确认样本仍能解析出业务字段；
//! 2. 与只含路径和类型的基线比较，发现缺失字段、改型和新增字段。
//!
//! 报告不包含响应正文、Cookie、订单号、乘客信息或票据。

mod baseline;
mod checks;
mod checks_extra;
mod shape;

use anyhow::{Result, bail};
use serde::Serialize;
use std::path::PathBuf;
use train_core::is_iso_date;

use crate::data_source::UpstreamOrigins;
use crate::online::OnlineTransport;
use baseline::Baseline;
use shape::{Shape, compare};

const REPORT_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct AuditOptions {
    pub train: Option<String>,
    pub date: String,
    pub from: String,
    pub to: String,
    pub timeout_ms: u64,
    pub include_account: bool,
    pub strict: bool,
    pub baseline_path: Option<PathBuf>,
    pub update_baseline: bool,
    pub origins: UpstreamOrigins,
}

impl Default for AuditOptions {
    fn default() -> Self {
        Self {
            train: None,
            date: jiff::ZonedDateTime::now()
                .date()
                .checked_add(jiff::Span::new().days(5))
                .expect("today plus five days is a valid date")
                .to_string(),
            from: "北京南".to_string(),
            to: "上海虹桥".to_string(),
            timeout_ms: 12_000,
            include_account: false,
            strict: false,
            baseline_path: None,
            update_baseline: false,
            origins: UpstreamOrigins::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditStatus {
    Ok,
    Changed,
    Drift,
    Error,
    Skipped,
}

impl AuditStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Changed => "changed",
            Self::Drift => "drift",
            Self::Error => "error",
            Self::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    Missing,
    TypeChanged,
    NewField,
    ParseError,
    Semantic,
    Http,
    Network,
    PathChanged,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditIssue {
    pub kind: IssueKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actual: Vec<String>,
    pub message: String,
}

impl AuditIssue {
    pub(crate) fn new(kind: IssueKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            path: None,
            expected: None,
            actual: Vec::new(),
            message: message.into(),
        }
    }

    pub(crate) fn at_path(
        kind: IssueKind,
        path: impl Into<String>,
        expected: Option<String>,
        actual: Vec<String>,
    ) -> Self {
        let path = path.into();
        let message = match kind {
            IssueKind::Missing => format!("基线字段缺失：{path}"),
            IssueKind::TypeChanged => format!(
                "字段类型变化：{path} 期望 {}，实际 {}",
                expected.as_deref().unwrap_or("?"),
                actual.join("|")
            ),
            IssueKind::NewField => format!("发现新增字段：{path}"),
            _ => path.clone(),
        };
        Self {
            kind,
            path: Some(path),
            expected,
            actual,
            message,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckReport {
    pub id: String,
    pub title: String,
    pub status: AuditStatus,
    pub elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<AuditIssue>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditSummary {
    pub ok: usize,
    pub changed: usize,
    pub drift: usize,
    pub error: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditReport {
    pub version: u32,
    pub generated_at: String,
    pub baseline: String,
    pub strict: bool,
    pub ok: bool,
    pub summary: AuditSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline_updated: Option<String>,
    pub checks: Vec<CheckReport>,
}

pub struct AuditRun {
    pub report: AuditReport,
    pub baseline_written: bool,
}

pub(crate) struct CheckDraft {
    pub(crate) id: &'static str,
    pub(crate) title: &'static str,
    pub(crate) status: AuditStatus,
    pub(crate) reason: Option<String>,
    pub(crate) issues: Vec<AuditIssue>,
    pub(crate) notes: Vec<String>,
    pub(crate) shape: Option<Shape>,
    pub(crate) elapsed_ms: u64,
}

impl CheckDraft {
    pub(crate) fn ok(
        id: &'static str,
        title: &'static str,
        notes: Vec<String>,
        shape: Shape,
    ) -> Self {
        Self {
            id,
            title,
            status: AuditStatus::Ok,
            reason: None,
            issues: Vec::new(),
            notes,
            shape: Some(shape),
            elapsed_ms: 0,
        }
    }

    pub(crate) fn skipped(
        id: &'static str,
        title: &'static str,
        reason: impl Into<String>,
        shape: Option<Shape>,
    ) -> Self {
        Self {
            id,
            title,
            status: AuditStatus::Skipped,
            reason: Some(reason.into()),
            issues: Vec::new(),
            notes: Vec::new(),
            shape,
            elapsed_ms: 0,
        }
    }
}

pub async fn run(transport: &dyn OnlineTransport, options: &AuditOptions) -> Result<AuditRun> {
    if !is_iso_date(&options.date) {
        bail!("date 需要 YYYY-MM-DD，收到：{}", options.date);
    }
    if options.update_baseline && options.baseline_path.is_none() {
        bail!("更新基线需要显式指定 --baseline <路径>");
    }

    let (baseline, baseline_label) = match &options.baseline_path {
        Some(path) => (Baseline::load(path)?, path.display().to_string()),
        None => (Baseline::embedded()?, "embedded".to_string()),
    };
    let mut next_baseline = baseline.clone();
    let drafts = checks::run_all(transport, options).await;
    let mut checks = Vec::with_capacity(drafts.len());

    for draft in drafts {
        let mut status = draft.status;
        let mut issues = draft.issues;
        let mut notes = draft.notes;
        if let Some(shape) = &draft.shape
            && let Some(expected) = baseline.paths(draft.id)
        {
            let (drifts, added) = compare(expected, shape);
            for drift in drifts {
                let kind = if drift.actual.is_empty() {
                    IssueKind::Missing
                } else {
                    IssueKind::TypeChanged
                };
                issues.push(AuditIssue::at_path(
                    kind,
                    drift.path,
                    Some(drift.expected),
                    drift.actual,
                ));
            }
            for path in added {
                issues.push(AuditIssue::at_path(
                    IssueKind::NewField,
                    path,
                    None,
                    Vec::new(),
                ));
            }
        }
        for issue in &issues {
            status = merge_status(status, issue_status(issue.kind));
        }
        let baseline_replaceable = can_replace_baseline(status, &issues, draft.shape.is_some());
        if options.update_baseline
            && baseline_replaceable
            && let Some(shape) = draft.shape.clone()
        {
            next_baseline.set_paths(draft.id, shape);
        }
        if options.update_baseline && matches!(status, AuditStatus::Drift | AuditStatus::Error) {
            notes.push("未更新该接口的基线，先修复解析或确认上游变更".to_string());
        }
        checks.push(CheckReport {
            id: draft.id.to_string(),
            title: draft.title.to_string(),
            status,
            elapsed_ms: draft.elapsed_ms,
            reason: draft.reason,
            issues,
            notes,
        });
    }

    let mut summary = AuditSummary::default();
    for check in &checks {
        match check.status {
            AuditStatus::Ok => summary.ok += 1,
            AuditStatus::Changed => summary.changed += 1,
            AuditStatus::Drift => summary.drift += 1,
            AuditStatus::Error => summary.error += 1,
            AuditStatus::Skipped => summary.skipped += 1,
        }
    }
    let ok = summary.drift == 0 && summary.error == 0 && (!options.strict || summary.changed == 0);
    let baseline_updated = if options.update_baseline {
        let path = options
            .baseline_path
            .as_ref()
            .expect("更新基线已在上方校验路径");
        next_baseline.save(path)?;
        Some(path.display().to_string())
    } else {
        None
    };
    Ok(AuditRun {
        report: AuditReport {
            version: REPORT_VERSION,
            generated_at: iso_now(),
            baseline: baseline_label,
            strict: options.strict,
            ok,
            summary,
            baseline_updated: baseline_updated.clone(),
            checks,
        },
        baseline_written: baseline_updated.is_some(),
    })
}

fn issue_status(kind: IssueKind) -> AuditStatus {
    match kind {
        IssueKind::NewField | IssueKind::PathChanged => AuditStatus::Changed,
        IssueKind::Http | IssueKind::Network => AuditStatus::Error,
        IssueKind::Missing
        | IssueKind::TypeChanged
        | IssueKind::ParseError
        | IssueKind::Semantic => AuditStatus::Drift,
    }
}

fn merge_status(current: AuditStatus, incoming: AuditStatus) -> AuditStatus {
    use AuditStatus::{Changed, Drift, Error, Ok, Skipped};
    match (current, incoming) {
        (Error, _) | (_, Error) => Error,
        (Drift, _) | (_, Drift) => Drift,
        (Changed, _) | (_, Changed) => Changed,
        (Skipped, _) | (_, Skipped) => Skipped,
        (Ok, Ok) => Ok,
    }
}

fn can_replace_baseline(status: AuditStatus, issues: &[AuditIssue], has_shape: bool) -> bool {
    has_shape
        && match status {
            AuditStatus::Ok => issues.is_empty(),
            AuditStatus::Changed => {
                !issues.is_empty() && issues.iter().all(|issue| issue.kind == IssueKind::NewField)
            }
            AuditStatus::Drift | AuditStatus::Error | AuditStatus::Skipped => false,
        }
}

fn iso_now() -> String {
    format!("{:.3}", jiff::Timestamp::now())
}

pub fn format_report(report: &AuditReport) -> String {
    let mut lines = vec![format!(
        "12306 API 巡检：{}（基线：{}）",
        report.generated_at, report.baseline
    )];
    for check in &report.checks {
        lines.push(format!(
            "[{}] {} — {}",
            check.status.label(),
            check.title,
            check.reason.as_deref().unwrap_or("")
        ));
        for note in &check.notes {
            lines.push(format!("  {note}"));
        }
        for issue in &check.issues {
            let marker = match issue.kind {
                IssueKind::NewField => "+",
                IssueKind::Missing => "-",
                IssueKind::TypeChanged => "~",
                _ => "!",
            };
            lines.push(format!("  {marker} {}", issue.message));
        }
    }
    lines.push(format!(
        "合计：ok {}，changed {}，drift {}，error {}，skipped {}{}",
        report.summary.ok,
        report.summary.changed,
        report.summary.drift,
        report.summary.error,
        report.summary.skipped,
        if report.ok { "" } else { "；需要处理" }
    ));
    if let Some(path) = &report.baseline_updated {
        lines.push(format!("基线已写入：{path}"));
    }
    lines.push(String::new());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::online::{HttpRequest, HttpResponse};
    use std::sync::Mutex;

    #[derive(Default)]
    struct CaptureTransport {
        urls: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl OnlineTransport for CaptureTransport {
        async fn request(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
            self.urls.lock().unwrap().push(request.url.clone());
            Err("离线巡检测试不访问网络".to_string())
        }
    }

    fn example_origins() -> UpstreamOrigins {
        UpstreamOrigins {
            kyfw: Some("https://kyfw.example.com".to_string()),
            mobile: Some("https://mobile.example.com".to_string()),
            search: Some("https://search.example.com".to_string()),
            web: Some("https://www.example.com".to_string()),
        }
    }

    fn audit_options(origins: UpstreamOrigins) -> AuditOptions {
        AuditOptions {
            date: "2026-12-12".to_string(),
            origins,
            ..AuditOptions::default()
        }
    }

    #[tokio::test]
    async fn audit_targets_injected_origins_only() {
        let transport = CaptureTransport::default();
        run(&transport, &audit_options(example_origins()))
            .await
            .unwrap();

        let urls = transport.urls.lock().unwrap();
        assert!(!urls.is_empty());
        assert!(
            urls.iter()
                .any(|url| url.starts_with("https://kyfw.example.com/")),
            "巡检没有使用注入的 kyfw 入口：{urls:?}"
        );
        for url in urls.iter() {
            assert!(!url.contains("12306.cn"), "巡检仍访问写死的主机：{url}");
        }
    }

    #[tokio::test]
    async fn audit_without_origins_reports_missing_entry() {
        let transport = CaptureTransport::default();
        let outcome = run(&transport, &audit_options(UpstreamOrigins::default()))
            .await
            .unwrap();

        assert!(outcome.report.checks.iter().any(|check| {
            check
                .issues
                .iter()
                .any(|issue| issue.message.contains("未配置 12306 在线入口 `kyfw`"))
        }));
        assert!(!outcome.report.ok);
        assert!(
            transport
                .urls
                .lock()
                .unwrap()
                .iter()
                .all(|url| !url.contains("12306.cn"))
        );
    }

    #[test]
    fn status_merge_keeps_the_most_severe_result() {
        assert_eq!(
            merge_status(AuditStatus::Ok, AuditStatus::Changed),
            AuditStatus::Changed
        );
        assert_eq!(
            merge_status(AuditStatus::Changed, AuditStatus::Drift),
            AuditStatus::Drift
        );
        assert_eq!(
            merge_status(AuditStatus::Drift, AuditStatus::Error),
            AuditStatus::Error
        );
        assert_eq!(
            merge_status(AuditStatus::Skipped, AuditStatus::Ok),
            AuditStatus::Skipped
        );
    }

    #[test]
    fn baseline_only_accepts_clean_or_new_fields() {
        assert!(can_replace_baseline(AuditStatus::Ok, &[], true));
        assert!(!can_replace_baseline(AuditStatus::Ok, &[], false));
        assert!(can_replace_baseline(
            AuditStatus::Changed,
            &[AuditIssue::at_path(
                IssueKind::NewField,
                "$.data.new",
                None,
                Vec::new()
            )],
            true
        ));
        assert!(!can_replace_baseline(
            AuditStatus::Changed,
            &[AuditIssue::new(IssueKind::PathChanged, "路径变化")],
            true
        ));
        assert!(!can_replace_baseline(
            AuditStatus::Drift,
            &[AuditIssue::new(IssueKind::Semantic, "语义异常")],
            true
        ));
        assert!(!can_replace_baseline(AuditStatus::Skipped, &[], true));
    }
}
