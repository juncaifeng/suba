use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use suba_client::Client;
use suba_core::model::{FeedPatch, ItemFilter, ItemPatch, NewFeed};
use suba_core::util::html_to_text;

#[derive(Debug, Parser)]
#[command(name = "suba", version, about = "订阅采集与阅读：HTTP API + CLI 统一")]
struct Cli {
    /// 服务端地址（默认 http://127.0.0.1:7788）
    #[arg(long = "url", global = true, env = "SUBA_URL")]
    server: Option<String>,
    /// API token（默认读取数据目录下的 token 文件）
    #[arg(long, global = true, env = "SUBA_TOKEN")]
    token: Option<String>,
    /// 输出 JSON（便于脚本和 AI agent 使用）
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// 启动本地服务（API + 后台采集调度）
    Serve {
        #[arg(long, default_value = "127.0.0.1:7788")]
        addr: String,
        /// 数据目录（默认 ~/.suba）
        #[arg(long)]
        data: Option<PathBuf>,
    },
    /// 添加订阅：给一个站点或 Feed URL，自动发现
    Add {
        url: String,
        #[arg(short, long)]
        folder: Option<String>,
        /// 强制使用已安装的 recipe（网页抓取）
        #[arg(short, long)]
        recipe: Option<String>,
        #[arg(short, long)]
        title: Option<String>,
    },
    /// 列出订阅源与未读数
    Feeds,
    /// 列出文章
    Ls {
        #[arg(short, long)]
        feed: Option<i64>,
        #[arg(short, long)]
        unread: bool,
        #[arg(short, long)]
        starred: bool,
        #[arg(long, default_value_t = 30)]
        limit: i64,
        #[arg(long)]
        q: Option<String>,
    },
    /// 阅读一篇文章
    Read { id: i64 },
    /// 抓取原文全文并写回文章
    Fulltext { id: i64 },
    /// 搜索文章
    Search { q: String },
    /// 刷新订阅（不带 id 则全部刷新）
    Refresh { id: Option<i64> },
    /// 浏览预置订阅（本地市场）
    Presets,
    /// 添加一个预置订阅（例如 ai-official）
    PresetAdd { id: String },
    /// 删除订阅源
    Rm { id: i64 },
    /// 把文章标记为已读/未读/星标
    Mark {
        id: i64,
        #[arg(long)]
        unread: bool,
        #[arg(long)]
        star: bool,
        #[arg(long)]
        unstar: bool,
        #[arg(long)]
        archive: bool,
    },
    /// 导入 OPML
    Import { file: String },
    /// 导出 OPML（不写文件则输出到 stdout）
    Export { file: Option<String> },
    /// 列出分组
    Folders,
    /// 管理分组
    Folder {
        #[command(subcommand)]
        cmd: FolderCommand,
    },
    /// 把订阅源移动到分组（folder 传 - 表示移出分组）
    Mv { id: i64, folder: String },
    /// 把整个源的文章标记为已读（不带 feed 则全部）
    #[command(name = "readall", visible_alias = "read-all")]
    ReadAll {
        #[arg(short, long)]
        feed: Option<i64>,
    },
    /// 启动桌面 UI（suba-ui 与 suba 同目录）
    Ui,
    /// recipe 市场
    Market {
        #[command(subcommand)]
        cmd: MarketCommand,
    },
    /// 探测一个站点有没有可订阅的 Feed / recipe
    Discover { url: String },
    /// 统计信息
    Stats,
    /// 自检：服务是否在线、token、数据目录
    Doctor,
}

#[derive(Debug, Subcommand)]
enum FolderCommand {
    /// 列出分组
    List,
    /// 新建分组
    Add { name: String },
    /// 删除分组（订阅源会回到未分组，不删除）
    Rm { id: i64 },
}

#[derive(Debug, Subcommand)]
enum MarketCommand {
    /// 浏览市场
    List {
        #[arg(long)]
        refresh: bool,
    },
    /// 安装一个 recipe
    Install { id: String },
    /// 已安装的 recipe
    Installed,
    /// 卸载 recipe
    Remove { id: String },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Command::Serve { addr, data } => serve(addr, data),
        Command::Ui => launch_ui(),
        cmd => {
            let client = client_from(cli.server, cli.token)?;
            run(&client, cmd, cli.json)
        }
    }
}

fn launch_ui() -> Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| anyhow::anyhow!("cannot locate the suba executable"))?;
    let name = if cfg!(windows) { "suba-ui.exe" } else { "suba-ui" };
    let ui = dir.join(name);
    if !ui.exists() {
        bail!(
            "找不到 {}，请把 suba-ui 与 suba 解压到同一目录",
            ui.display()
        );
    }
    std::process::Command::new(&ui).spawn()?;
    println!("启动 {}", ui.display());
    Ok(())
}

fn client_from(url: Option<String>, token: Option<String>) -> Result<Client> {
    match (url, token) {
        (Some(url), Some(token)) => Client::new(url, token),
        (Some(url), None) => Client::new(
            url,
            std::fs::read_to_string(suba_core::default_data_dir().join("token"))
                .map(|t| t.trim().to_string())
                .unwrap_or_default(),
        ),
        (None, token) => match token {
            Some(token) => Client::new("http://127.0.0.1:7788", token),
            None => Client::from_env(),
        },
    }
}

fn serve(addr: String, data: Option<PathBuf>) -> Result<()> {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let data = data.unwrap_or_else(suba_core::default_data_dir);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("build tokio runtime")?;
    runtime.block_on(async move {
        let core = suba_core::Core::open(&data)?;
        let _scheduler = suba_core::scheduler::spawn(core.clone());
        println!("data dir: {}", data.display());
        suba_api::serve(core, &addr).await
    })
}

fn run(client: &Client, cmd: Command, json: bool) -> Result<()> {
    match cmd {
        Command::Add {
            url,
            folder,
            recipe,
            title,
        } => {
            let feed = client.add_feed(&NewFeed {
                url,
                folder,
                recipe_id: recipe,
                title,
                ..Default::default()
            })?;
            if json {
                println!("{}", serde_json::to_string_pretty(&feed)?);
            } else {
                println!(
                    "added #{} {}  ({} unread){}",
                    feed.id,
                    feed.title,
                    feed.unread,
                    if feed.kind == "article" { "  [article]" } else { "" }
                );
            }
        }
        Command::Feeds => {
            let feeds = client.feeds()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&feeds)?);
            } else if feeds.is_empty() {
                println!("还没有订阅。试试 suba add <url> 或 suba import subscriptions.opml。");
            } else {
                for feed in feeds {
                    let flag = if feed.last_error.is_some() { "!" } else { " " };
                    println!(
                        "{:>4} {}{:>4}  {:<36} {}",
                        feed.id, flag, feed.unread, truncate(&feed.title, 36), feed.url
                    );
                    if let Some(err) = &feed.last_error {
                        println!("        -> {err}");
                    }
                }
            }
        }
        Command::Ls {
            feed,
            unread,
            starred,
            limit,
            q,
        } => {
            let items = client.items(&ItemFilter {
                feed_id: feed,
                unread: unread.then_some(true),
                starred: starred.then_some(true),
                q,
                limit: Some(limit),
                ..Default::default()
            })?;
            if json {
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else {
                for item in items {
                    let marker = if item.read { " " } else { "*" };
                    let star = if item.starred { "!" } else { " " };
                    let when = item
                        .published_at
                        .or(Some(item.fetched_at))
                        .map(|t| t.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
                        .unwrap_or_default();
                    println!(
                        "{:>7} {marker}{star} {when}  {:<40} [{}]",
                        item.id,
                        truncate(&item.title, 40),
                        truncate(&item.feed_title, 18)
                    );
                }
            }
        }
        Command::Read { id } => {
            let item = client.item(id)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&item)?);
            } else {
                println!("{}", item.title);
                let meta = [
                    item.feed_title.clone(),
                    item.author.clone(),
                    item.published_at
                        .map(|t| {
                            t.with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M")
                                .to_string()
                        })
                        .unwrap_or_default(),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                if !meta.is_empty() {
                    println!("{meta}");
                }
                if !item.link.is_empty() {
                    println!("{}", item.link);
                }
                println!();
                let body = html_to_text(&item.content);
                let body = if body.is_empty() { &item.summary } else { &body };
                println!("{body}");
            }
            let _ = client.patch_item(
                id,
                &ItemPatch {
                    read: Some(true),
                    ..Default::default()
                },
            );
        }
        Command::Search { q } => {
            let items = client.search(&q)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else if items.is_empty() {
                println!("没有匹配的文章。");
            } else {
                for item in items {
                    println!(
                        "{:>7}  {:<44} [{}]",
                        item.id,
                        truncate(&item.title, 44),
                        item.feed_title
                    );
                }
            }
        }
        Command::Presets => {
            let presets = client.presets()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&presets)?);
            } else if presets.is_empty() {
                println!("没有可用预置；检查数据目录下的 presets/");
            } else {
                for preset in presets {
                    println!(
                        "{:<20} {}  ({} 个源)",
                        preset.id,
                        preset.title,
                        preset.sources.len()
                    );
                    if !preset.description.is_empty() {
                        println!("  {}", preset.description);
                    }
                }
            }
        }
        Command::PresetAdd { id } => {
            let result = client.install_preset(&id)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                let added = result.get("added").and_then(|v| v.as_u64()).unwrap_or(0);
                println!("preset {id}: added {added}");
                if let Some(failed) = result.get("failed").and_then(|v| v.as_array()) {
                    for failure in failed {
                        println!(
                            "  failed {}: {}",
                            failure.get("url").and_then(|v| v.as_str()).unwrap_or(""),
                            failure.get("error").and_then(|v| v.as_str()).unwrap_or("")
                        );
                    }
                }
            }
        }
        Command::Fulltext { id } => {
            let item = client.fetch_fulltext(id)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&item)?);
            } else {
                println!("{}\n", item.title);
                println!("{}", html_to_text(&item.content));
            }
        }
        Command::Refresh { id } => match id {
            Some(id) => {
                let inserted = client.refresh_feed(id)?;
                println!("feed #{id}: +{inserted}");
            }
            None => {
                let mut total = 0;
                for feed in client.feeds()? {
                    match client.refresh_feed(feed.id) {
                        Ok(inserted) => {
                            total += inserted;
                            if inserted > 0 {
                                println!("{:>4} {:<40} +{inserted}", feed.id, truncate(&feed.title, 40));
                            }
                        }
                        Err(err) => println!("{:>4} {}: {err}", feed.id, truncate(&feed.title, 40)),
                    }
                }
                println!("done, +{total} new items");
            }
        },
        Command::Rm { id } => {
            client.delete_feed(id)?;
            println!("deleted feed #{id}");
        }
        Command::Mark {
            id,
            unread,
            star,
            unstar,
            archive,
        } => {
            let patch = ItemPatch {
                read: if unread { Some(false) } else { Some(true) },
                starred: if star {
                    Some(true)
                } else if unstar {
                    Some(false)
                } else {
                    None
                },
                archived: if archive { Some(true) } else { None },
            };
            client.patch_item(id, &patch)?;
            println!("updated item #{id}");
        }
        Command::Import { file } => {
            let bytes = std::fs::read(&file).with_context(|| format!("read {file}"))?;
            let count = client.import_opml(&bytes)?;
            println!("imported {count} feeds from {file}");
        }
        Command::Export { file } => {
            let body = client.export_opml()?;
            match file {
                Some(file) => {
                    std::fs::write(&file, &body)?;
                    println!("wrote {file}");
                }
                None => print!("{body}"),
            }
        }
        Command::Folders => {
            let folders = client.folders()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&folders)?);
            } else if folders.is_empty() {
                println!("没有分组。");
            } else {
                for folder in folders {
                    println!("{:>4}  {}", folder.id, folder.name);
                }
            }
        }
        Command::Folder { cmd } => match cmd {
            FolderCommand::List => {
                let folders = client.folders()?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&folders)?);
                } else if folders.is_empty() {
                    println!("没有分组。");
                } else {
                    for folder in folders {
                        println!("{:>4}  {}", folder.id, folder.name);
                    }
                }
            }
            FolderCommand::Add { name } => {
                let folder = client.create_folder(&name)?;
                println!("created folder #{} {}", folder.id, folder.name);
            }
            FolderCommand::Rm { id } => {
                client.delete_folder(id)?;
                println!("deleted folder #{id}");
            }
        },
        Command::Mv { id, folder } => {
            let target = if folder == "-" || folder.trim().is_empty() {
                None
            } else {
                Some(folder)
            };
            let feed = client.patch_feed(
                id,
                &FeedPatch {
                    folder: Some(target),
                    ..Default::default()
                },
            )?;
            println!("moved #{} {}", feed.id, feed.title);
        }
        Command::ReadAll { feed } => {
            let marked = match feed {
                Some(id) => client.mark_feed_read(id)?,
                None => {
                    let mut total = 0;
                    for feed in client.feeds()? {
                        total += client.mark_feed_read(feed.id)?;
                    }
                    total
                }
            };
            println!("marked {marked} items read");
        }
        Command::Market { cmd } => market(client, cmd, json)?,
        Command::Discover { url } => {
            let found = client.discover(&url)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&found)?);
            } else {
                for entry in found {
                    println!(
                        "{:<7} {}{}",
                        entry.kind,
                        entry.title,
                        entry
                            .recipe_id
                            .as_ref()
                            .map(|id| format!("  (recipe: {id})"))
                            .unwrap_or_default()
                    );
                    println!("        {}", entry.url);
                }
            }
        }
        Command::Stats => {
            let stats = client.stats()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&stats)?);
            } else {
                println!(
                    "feeds {} · folders {} · items {} · unread {} · starred {}",
                    stats.feeds, stats.folders, stats.items, stats.unread, stats.starred
                );
            }
        }
        Command::Doctor => doctor(client, json)?,
        Command::Serve { .. } | Command::Ui => unreachable!(),
    }
    Ok(())
}

fn market(client: &Client, cmd: MarketCommand, json: bool) -> Result<()> {
    match cmd {
        MarketCommand::List { refresh } => {
            let value = client.market(refresh)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&value)?);
                return Ok(());
            }
            let installed: Vec<String> = value
                .get("installed")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let recipes = value
                .pointer("/manifest/recipes")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            if recipes.is_empty() {
                println!("市场暂无可安装的 recipe。");
            }
            for entry in recipes {
                let id = entry.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let title = entry.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let mark = if installed.iter().any(|i| i == id) { "x" } else { " " };
                println!("{mark} {:<24} {}", id, title);
                if let Some(desc) = entry.get("description").and_then(|v| v.as_str()) {
                    if !desc.is_empty() {
                        println!("  {desc}");
                    }
                }
            }
        }
        MarketCommand::Install { id } => {
            let recipe = client.install_recipe(&id)?;
            println!("installed recipe {} ({})", recipe.id, recipe.title);
        }
        MarketCommand::Installed => {
            let recipes = client.recipes()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&recipes)?);
            } else if recipes.is_empty() {
                println!("没有安装 recipe。");
            } else {
                for recipe in recipes {
                    println!("{:<24} {}", recipe.id, recipe.title);
                }
            }
        }
        MarketCommand::Remove { id } => {
            client.remove_recipe(&id)?;
            println!("removed recipe {id}");
        }
    }
    Ok(())
}

fn doctor(client: &Client, json: bool) -> Result<()> {
    let health = client.health();
    let stats = client.stats();
    let data_dir = suba_core::default_data_dir();
    let report = serde_json::json!({
        "base": client.base(),
        "data_dir": data_dir.display().to_string(),
        "token_file": data_dir.join("token").display().to_string(),
        "healthy": health.is_ok(),
        "health": health.ok(),
        "stats": stats.ok(),
    });
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("server : {}", client.base());
    println!("data   : {}", data_dir.display());
    match report.get("health") {
        Some(value) if !value.is_null() => println!("health : ok ({value})"),
        _ => println!("health : DOWN (run suba serve first)"),
    }
    if let Some(stats) = report.get("stats").filter(|v| !v.is_null()) {
        println!("stats  : {stats}");
    }
    Ok(())
}

fn truncate(value: &str, max: usize) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= max {
        return value.to_string();
    }
    chars[..max.saturating_sub(1)].iter().collect::<String>() + "…"
}
