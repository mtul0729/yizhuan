//! 时刻表更新：默认 dry-run，`--apply` 时先整目录快照，失败或校验不通过自动回滚。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use train_core::lulutong::count_timetable_file_trains;
use train_core::snapshot_commit::StagedSnapshotCommit;
use train_host::blocking::TokioBlockingBridge;
use train_host::data::{absolute_path, resolve_writable_data_dir, update_cache_dir};
use train_host::data_source::{self, DataSourceConfig, PackageSource, PreferredUpdate};
use train_host::lulutong_update::{
    AsyncNetworkBridge, LuLuTongMaterializer, prepare_update_with_source_async,
};
use train_host::manifest;
use train_host::package_update::install_package_source_async;
use train_host::snapshots::{
    SqliteIdentityStore, SqliteSnapshotLedger, import_station_codes_from_runtime,
    open_snapshots_db, resolve_snapshot_db,
};

use crate::args::UpdateArgs;
use crate::runtime::block_on;

const KEEP_SNAPSHOTS: usize = 10;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TimetableSummary {
    version: String,
    service_date: String,
    train_count: usize,
    size: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateResult {
    applied: bool,
    data_dir: PathBuf,
    snapshot: String,
    before: Option<TimetableSummary>,
    after: TimetableSummary,
    outcome: train_core::UpdateOutcome,
}

pub(crate) fn run(args: UpdateArgs) -> Result<ExitCode> {
    let data_dir = absolute_path(&resolve_writable_data_dir(args.data_dir.as_deref())?);
    let cache_dir = absolute_path(&args.cache_dir.clone().unwrap_or_else(update_cache_dir));
    let include_temp = args.with_temp || !args.no_temp;
    let add_stations = !args.no_new_stations;
    let apply = args.apply && !args.dry_run;
    let service_date = match args.date.as_deref() {
        Some(text) => parse_date(text)?,
        None => jiff::ZonedDateTime::now().date().to_string(),
    };

    if args.verbose {
        eprintln!("[cli] 数据目录：{}", data_dir.display());
    }
    let json = args.json;
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |line: &str| {
        if json {
            eprintln!("[update] {line}");
        } else {
            println!("[update] {line}");
        }
    });
    let source = block_on(data_source::resolve_async(&AsyncNetworkBridge, &data_dir))
        .map_err(anyhow::Error::msg)?;
    run_update(
        &args,
        &UpdateOptions {
            data_dir: &data_dir,
            cache_dir: &cache_dir,
            service_date: &service_date,
            apply,
            include_temp,
            add_stations,
            db: args.db.as_deref(),
            source: &source.config,
            log: &log,
        },
    )
}

struct UpdateOptions<'a> {
    data_dir: &'a Path,
    cache_dir: &'a Path,
    service_date: &'a str,
    apply: bool,
    include_temp: bool,
    add_stations: bool,
    db: Option<&'a Path>,
    source: &'a DataSourceConfig,
    log: &'a Arc<dyn Fn(&str) + Send + Sync>,
}

fn run_update(args: &UpdateArgs, options: &UpdateOptions<'_>) -> Result<ExitCode> {
    let data_dir = options.data_dir;
    let service_date = options.service_date;
    let apply = options.apply;
    let include_temp = options.include_temp;
    let log = options.log;
    let before = summarize(data_dir);
    if apply && !data_dir.exists() {
        fs::create_dir_all(data_dir)
            .with_context(|| format!("创建数据目录失败：{}", data_dir.display()))?;
    }

    log(&format!("目标数据目录：{}", data_dir.display()));
    if before.is_none() {
        log("数据目录还没有列车时刻表.txt，将按数据源初始化");
    }
    log(&format!(
        "开行日期：{service_date}，临客补录：{}，模式：{}",
        if include_temp { "开" } else { "关" },
        if apply { "apply" } else { "dry-run" }
    ));

    let mut temp_root: Option<PathBuf> = None;
    let mut snapshot: Option<PathBuf> = None;
    let work_dir;
    if apply {
        let snapshot_root = data_dir
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("snapshots");
        let path = snapshot_root.join(snapshot_stamp());
        copy_dir(data_dir, &path)?;
        log(&format!("已快照到 {}", path.display()));
        prune_snapshots(&snapshot_root)?;
        snapshot = Some(path);
        work_dir = data_dir.to_path_buf();
    } else {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-data-{}-{}",
            jiff::Timestamp::now().as_millisecond(),
            std::process::id()
        ));
        work_dir = root.join("data");
        copy_dir(data_dir, &work_dir)?;
        temp_root = Some(root);
    }

    let done = Arc::new(AtomicBool::new(false));
    if let Some(path) = &snapshot {
        install_signal_rollback(data_dir, path, done.clone(), log.as_ref());
    }

    let result = match options.source.preferred_update() {
        Some(PreferredUpdate::Lulutong(_)) => {
            update_work_dir(options, &work_dir, before.clone(), snapshot.as_deref())
        }
        Some(PreferredUpdate::Package(package)) => update_package_work_dir(
            options,
            package,
            &work_dir,
            before.clone(),
            snapshot.as_deref(),
        ),
        None => bail!("数据源没有可用的更新来源"),
    };
    done.store(true, Ordering::SeqCst);

    if result.is_err()
        && let Some(path) = &snapshot
    {
        log(&format!("更新异常，回滚到快照 {}", path.display()));
        restore_snapshot(data_dir, path)?;
    }
    if let Some(root) = temp_root {
        let _ = fs::remove_dir_all(root);
    }
    let output = result?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        println!(
            "\n{}：{}",
            if output.applied {
                "已写入"
            } else {
                "dry-run 完成，未写入"
            },
            output.data_dir.display()
        );
        if let Some(before) = &output.before {
            println!("数据版本：{} → {}", before.version, output.after.version);
            println!(
                "开行日期：{} → {}",
                before.service_date, output.after.service_date
            );
            println!(
                "车次：{} → {}",
                before.train_count, output.after.train_count
            );
            println!("时刻表大小：{} → {} 字节", before.size, output.after.size);
        }
        if !output.snapshot.is_empty() {
            println!("快照：{}", output.snapshot);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn update_work_dir(
    options: &UpdateOptions<'_>,
    work_dir: &Path,
    before: Option<TimetableSummary>,
    snapshot: Option<&Path>,
) -> Result<UpdateResult> {
    let UpdateOptions {
        data_dir,
        cache_dir,
        service_date,
        apply,
        include_temp,
        add_stations,
        db,
        log,
        ..
    } = *options;
    let db_path = if apply {
        resolve_snapshot_db(work_dir, db)
    } else {
        work_dir.join("snapshots.db")
    };
    open_snapshots_db(&db_path)
        .with_context(|| format!("打开快照数据库失败：{}", db_path.display()))?;

    let mut staged = StagedSnapshotCommit::new(service_date).map_err(anyhow::Error::msg)?;
    let Some(PreferredUpdate::Lulutong(lulutong)) = options.source.preferred_update() else {
        bail!("内部错误：增量更新收到非路路通数据源");
    };
    let prepared = block_on(prepare_update_with_source_async(
        &AsyncNetworkBridge,
        cache_dir,
        &lulutong.version_url,
        &lulutong.data_urls,
        lulutong.sha256.as_deref(),
        &|line| log(line),
    ))
    .map_err(|error| anyhow::anyhow!("更新失败：{error}"))?;
    let mut materializer = LuLuTongMaterializer::new(
        cache_dir.to_path_buf(),
        work_dir.to_path_buf(),
        jiff::Timestamp::now().as_millisecond(),
        include_temp,
        {
            let log = log.clone();
            move |line| log(line)
        },
    )
    .with_prepared(prepared);
    let outcome = block_on(materializer.materialize_all_async(
        service_date,
        &mut staged,
        0,
        add_stations,
        &TokioBlockingBridge,
    ))
    .map_err(|error| anyhow::anyhow!("更新失败：{error}"))?;
    if !outcome.success {
        bail!("更新失败：{}", outcome.message);
    }

    let now_ms = jiff::Timestamp::now().as_millisecond();
    let mut ledger = SqliteSnapshotLedger::open(&db_path)
        .with_context(|| format!("打开快照数据库失败：{}", db_path.display()))?;
    ledger
        .commit_staged(&mut staged, now_ms, None)
        .map_err(|error| anyhow::anyhow!("写入日期快照失败：{error}"))?;
    match SqliteIdentityStore::open(&db_path).and_then(|store| {
        import_station_codes_from_runtime(&store, cache_dir, now_ms)
            .with_context(|| "导入站名电报码失败")
    }) {
        Ok(imported) if imported > 0 => log(&format!("已记录 {imported} 个站名电报码")),
        Ok(_) => {}
        Err(error) => log(&format!("站码导入失败（不影响更新）：{error}")),
    }

    block_on(manifest::write(work_dir))?;
    log(&format!(
        "已生成数据清单：{}",
        work_dir.join(manifest::DATA_MANIFEST_FILE).display()
    ));
    let written = block_on(manifest::read(work_dir))?;
    let problems = block_on(manifest::verify_against(work_dir, &written))?;
    if !problems.is_empty() {
        bail!("数据清单校验失败：{}", problems.join("；"));
    }

    let (problems, after) = verify(work_dir, before.as_ref());
    let Some(after) = after else {
        bail!("更新结果校验失败：没有生成列车时刻表.txt");
    };
    if !problems.is_empty() {
        bail!("更新结果校验失败：{}", problems.join("；"));
    }

    log(&format!(
        "补录临客：{} 趟；新增车站：{} 个",
        outcome.temp_trains, outcome.new_stations
    ));
    log(&format!(
        "{} {}",
        if apply {
            "已写入"
        } else {
            "dry-run 完成，未写入"
        },
        data_dir.display()
    ));
    Ok(UpdateResult {
        applied: apply,
        data_dir: data_dir.to_path_buf(),
        snapshot: snapshot
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        before,
        after,
        outcome,
    })
}

fn update_package_work_dir(
    options: &UpdateOptions<'_>,
    package: &PackageSource,
    work_dir: &Path,
    before: Option<TimetableSummary>,
    snapshot: Option<&Path>,
) -> Result<UpdateResult> {
    let log = options.log;
    log("正在导入完整数据包 ...");
    let summary = block_on(install_package_source_async(
        &AsyncNetworkBridge,
        options.cache_dir,
        work_dir,
        package,
        log.as_ref(),
    ))
    .map_err(|error| anyhow::anyhow!("导入完整数据包失败：{error}"))?;
    let Some(after) = summarize(work_dir) else {
        bail!("导入完整数据包后没有生成列车时刻表.txt");
    };
    let mut outcome = train_core::UpdateOutcome::ok(
        &summary.manifest.service_date,
        after.train_count,
        &summary.manifest.data_version,
    );
    outcome.message = format!(
        "已导入完整数据包（服务日 {}）",
        summary.manifest.service_date
    );
    log(&format!(
        "{} {}",
        if options.apply {
            "已写入"
        } else {
            "dry-run 完成，未写入"
        },
        options.data_dir.display()
    ));
    Ok(UpdateResult {
        applied: options.apply,
        data_dir: options.data_dir.to_path_buf(),
        snapshot: snapshot
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        before,
        after,
        outcome,
    })
}

fn parse_date(text: &str) -> Result<String> {
    let date: jiff::civil::Date = text
        .parse()
        .map_err(|error| anyhow::anyhow!("解析开行日期失败：{error}"))?;
    if date.to_string() != text {
        bail!("日期不合法：{text}");
    }
    Ok(date.to_string())
}

fn snapshot_stamp() -> String {
    jiff::ZonedDateTime::now()
        .date()
        .to_string()
        .replace('-', "")
        + "-"
        + &jiff::Timestamp::now().as_millisecond().to_string()
}

fn summarize(dir: &Path) -> Option<TimetableSummary> {
    let path = dir.join(train_host::data::TIMETABLE_FILE);
    let text = fs::read_to_string(&path).ok()?;
    let header = manifest::parse_timetable_header(&text);
    Some(TimetableSummary {
        version: header.data_version,
        service_date: header.service_date,
        train_count: count_timetable_file_trains(&text),
        size: fs::metadata(&path).ok()?.len(),
    })
}

fn verify(
    dir: &Path,
    before: Option<&TimetableSummary>,
) -> (Vec<String>, Option<TimetableSummary>) {
    let mut problems = Vec::new();
    for name in manifest::MANIFEST_DATA_FILES {
        let path = dir.join(name);
        match fs::metadata(&path) {
            Ok(meta) if meta.len() > 0 => {}
            _ => problems.push(format!("缺少或为空：{name}")),
        }
    }
    let Some(after) = summarize(dir) else {
        problems.push("没有生成列车时刻表.txt".to_string());
        return (problems, None);
    };
    if after.version.is_empty() {
        problems.push("时刻表缺少数据版本".to_string());
    }
    if after.service_date.is_empty() {
        problems.push("时刻表缺少开行日期".to_string());
    }
    if after.train_count <= 1000 {
        problems.push(format!("车次数异常：{}", after.train_count));
    }
    if let Some(before) = before
        && before.train_count > 1000
        && after.train_count * 2 < before.train_count
    {
        problems.push(format!(
            "车次数骤降：{} → {}",
            before.train_count, after.train_count
        ));
    }
    (problems, Some(after))
}

fn copy_dir(src: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest).with_context(|| format!("创建目录失败：{}", dest.display()))?;
    if !src.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(src).with_context(|| format!("读取目录失败：{}", src.display()))?
    {
        let entry = entry?;
        let name = entry.file_name();
        if name == "备份" {
            continue;
        }
        let target = dest.join(&name);
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)
                .with_context(|| format!("复制文件失败：{}", entry.path().display()))?;
        }
    }
    Ok(())
}

fn prune_snapshots(root: &Path) -> Result<()> {
    let Ok(entries) = fs::read_dir(root) else {
        return Ok(());
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    while paths.len() > KEEP_SNAPSHOTS {
        let oldest = paths.remove(0);
        fs::remove_dir_all(&oldest)
            .with_context(|| format!("清理旧快照失败：{}", oldest.display()))?;
    }
    Ok(())
}

fn restore_snapshot(data_dir: &Path, snapshot: &Path) -> Result<()> {
    fs::remove_dir_all(data_dir)
        .with_context(|| format!("清理数据目录失败：{}", data_dir.display()))?;
    copy_dir(snapshot, data_dir)
}

fn install_signal_rollback(
    data_dir: &Path,
    snapshot: &Path,
    done: Arc<AtomicBool>,
    log: &dyn Fn(&str),
) {
    let data_dir = data_dir.to_path_buf();
    let snapshot = snapshot.to_path_buf();
    let message = format!("收到中断信号，回滚到快照 {}", snapshot.display());
    let result = ctrlc::set_handler(move || {
        if done.load(Ordering::SeqCst) {
            return;
        }
        eprintln!("[update] {message}");
        if restore_snapshot(&data_dir, &snapshot).is_err() {
            eprintln!(
                "[update] 回滚失败，请手动从快照恢复：{}",
                snapshot.display()
            );
        }
        std::process::exit(130);
    });
    if let Err(error) = result {
        log(&format!("无法注册中断处理（不影响更新）：{error}"));
    }
}
