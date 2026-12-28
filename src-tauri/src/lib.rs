use futures_util::future::join_all;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;

const WALLHAVEN_API: &str = "https://wallhaven.cc/api/v1";
const OPENVERSE_API: &str = "https://api.openverse.org/v1";
const UNSPLASH_API: &str = "https://api.unsplash.com";
const PEXELS_API: &str = "https://api.pexels.com/v1";
const PIXABAY_API: &str = "https://pixabay.com/api/";
const GITHUB_REPO: &str = "xnors32/wallhubs";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchQuery {
    query: Option<String>,
    #[serde(default)]
    providers: Vec<String>,
    category: Option<String>,
    sort: Option<String>,
    aspect: Option<String>,
    #[serde(default)]
    min_width: Option<u32>,
    #[serde(default)]
    purity: Option<Vec<String>>,
    /// Stable random ordering seed (Wallhaven only supports it with
    /// `sorting=random`). Keeps paginated random results duplicate-free.
    seed: Option<String>,
    api_key: Option<String>,
    #[serde(default)]
    api_keys: HashMap<String, String>,
    page: Option<u32>,
    // Wallhaven always returns 24 results per page; per_page is accepted from
    // the client for forward-compatibility but not forwarded to the API.
    #[serde(default)]
    per_page: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Wallpaper {
    id: String,
    provider_id: String,
    title: String,
    description: Option<String>,
    thumbnail_url: String,
    preview_url: String,
    original_url: String,
    width: u32,
    height: u32,
    file_size: u64,
    file_type: String,
    author_name: String,
    source_url: String,
    colors: Vec<String>,
    tags: Vec<String>,
    category: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResponse {
    items: Vec<Wallpaper>,
    page: u32,
    has_more: bool,
    total: u64,
    #[serde(default)]
    warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderInfo {
    id: &'static str,
    name: &'static str,
    enabled: bool,
    implemented: bool,
}

fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn parse_resolution(value: &Value) -> (u32, u32) {
    value
        .as_str()
        .and_then(|raw| raw.split_once('x'))
        .and_then(|(width, height)| Some((width.parse::<u32>().ok()?, height.parse::<u32>().ok()?)))
        .unwrap_or((1920, 1080))
}

const DEFAULT_COLORS: [&str; 4] = ["#111a33", "#2b3d78", "#7d90ff", "#d6ddff"];

fn safe_dimensions(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        (1920, 1080)
    } else {
        (width, height)
    }
}

/// Every consumer assumes at least four palette entries (gradients/index 2).
fn ensure_colors(mut colors: Vec<String>) -> Vec<String> {
    colors.retain(|color| !color.trim().is_empty());
    while colors.len() < 4 {
        colors.push(DEFAULT_COLORS[colors.len() % DEFAULT_COLORS.len()].to_string());
    }
    colors.truncate(8);
    colors
}

fn extension_from_url(url: &str) -> Option<String> {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    let file = clean.rsplit('/').next()?;
    let ext = file.rsplit_once('.')?.1.trim().to_ascii_lowercase();
    if ext.is_empty() {
        None
    } else {
        Some(ext)
    }
}

fn normalize_file_type(raw: &str, url: &str) -> String {
    let candidate = if raw.trim().is_empty() {
        extension_from_url(url).unwrap_or_else(|| "jpg".to_string())
    } else {
        raw.trim()
            .trim_start_matches("image/")
            .to_ascii_lowercase()
    };
    match candidate.as_str() {
        "png" => "png".to_string(),
        "webp" => "webp".to_string(),
        _ => "jpg".to_string(),
    }
}

fn clean_title(text: &str, fallback: String) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return fallback;
    }
    let short: String = trimmed.chars().take(90).collect();
    capitalize(&short)
}

/// Accepts provider tags as-is and fills gaps with words from the title/alt
/// text so every provider exposes at least a few clickable tags.
fn normalize_tags(mut provided: Vec<String>, fallback_text: &str, category: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in provided.drain(..) {
        for part in raw.split(',') {
            let tag = part.trim();
            if tag.is_empty() {
                continue;
            }
            if !out.iter().any(|entry| entry.eq_ignore_ascii_case(tag)) {
                out.push(tag.to_string());
            }
        }
    }

    if out.len() < 5 {
        for word in fallback_text.split(|character: char| !character.is_alphanumeric()) {
            let word = word.trim();
            if word.len() < 4 {
                continue;
            }
            let lowered = word.to_ascii_lowercase();
            if !out.iter().any(|entry| entry.eq_ignore_ascii_case(&lowered)) {
                out.push(lowered);
            }
            if out.len() >= 6 {
                break;
            }
        }
    }

    if out.is_empty() && !category.trim().is_empty() {
        out.push(category.trim().to_string());
    }
    out.truncate(8);
    out
}

fn aspect_bucket(width: u32, height: u32) -> &'static str {
    let ratio = width as f64 / height.max(1) as f64;
    if ratio > 2.1 {
        "21:9"
    } else if ratio > 1.7 {
        "16:9"
    } else if ratio > 1.5 {
        "16:10"
    } else if ratio > 1.2 {
        "4:3"
    } else if ratio < 0.85 {
        "9:16"
    } else {
        "1:1"
    }
}

fn matches_filters(wallpaper: &Wallpaper, query: &SearchQuery) -> bool {
    if let Some(min_width) = query.min_width {
        if wallpaper.width < min_width {
            return false;
        }
    }
    if let Some(aspect) = query
        .aspect
        .as_deref()
        .map(str::trim)
        .filter(|aspect| !aspect.is_empty())
    {
        if aspect_bucket(wallpaper.width, wallpaper.height) != aspect {
            return false;
        }
    }
    true
}

fn orientation_for(aspect: Option<&str>) -> Option<&'static str> {
    match aspect.map(str::trim) {
        Some("21:9") | Some("16:9") | Some("16:10") | Some("4:3") => Some("landscape"),
        Some("9:16") => Some("portrait"),
        Some("1:1") => Some("square"),
        _ => None,
    }
}

fn effective_term(query: &SearchQuery) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(term) = query
        .query
        .as_deref()
        .map(str::trim)
        .filter(|term| !term.is_empty())
    {
        parts.push(term.to_string());
    }
    if let Some(category) = query
        .category
        .as_deref()
        .map(str::trim)
        .filter(|category| !category.is_empty() && *category != "all")
    {
        if !parts.iter().any(|part| part.eq_ignore_ascii_case(category)) {
            parts.push(category.to_string());
        }
    }
    parts.join(" ")
}

fn to_wallpaper(value: &Value) -> Option<Wallpaper> {
    let id = value["id"].as_str()?.to_string();
    let (width, height) = parse_resolution(&value["resolution"]);
    let (width, height) = safe_dimensions(width, height);
    let original = value["path"].as_str()?.to_string();
    let thumbs = &value["thumbs"];

    let thumbnail = thumbs["large"]
        .as_str()
        .or_else(|| thumbs["original"].as_str())
        .unwrap_or(&original)
        .to_string();
    // Wallhaven's thumbnails are tiny (~430px), so the preview modal uses the
    // original file (1080p+) while the grid keeps the cheap thumbnail.
    let preview = thumbnail.clone();

    let colors = ensure_colors(
        value["colors"]
            .as_array()
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| entry.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );

    let tags = value["tags"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| entry["name"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let title = tags
        .first()
        .map(|tag| capitalize(tag))
        .unwrap_or_else(|| format!("Wallhaven {}", id.to_uppercase()));

    let category = value["category"].as_str().unwrap_or("general").to_string();
    let author = value["uploader"]["username"]
        .as_str()
        .unwrap_or("Unknown artist")
        .to_string();
    let normalized_tags = normalize_tags(tags, &title, &category);

    Some(Wallpaper {
        id: id.clone(),
        provider_id: "wallhaven".to_string(),
        title,
        description: None,
        thumbnail_url: thumbnail,
        preview_url: preview,
        original_url: original.clone(),
        width,
        height,
        file_size: value["file_size"].as_u64().unwrap_or(0),
        file_type: normalize_file_type(
            value["file_type"].as_str().unwrap_or(""),
            &original,
        ),
        author_name: author,
        source_url: value["url"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("https://wallhaven.cc/w/{id}")),
        colors,
        tags: normalized_tags,
        category,
    })
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("Wallflow/0.1 (+https://github.com/wallflow)")
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|error| error.to_string())
}

fn with_api_key(
    request: reqwest::RequestBuilder,
    api_key: Option<&str>,
) -> reqwest::RequestBuilder {
    let key = api_key
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var("WALLHAVEN_API_KEY")
                .ok()
                .filter(|key| !key.trim().is_empty())
        });

    match key {
        Some(key) => request.query(&[("apikey", key)]),
        None => request,
    }
}

/// Wallhaven uses a three-bit purity mask: SFW=100, Sketchy=010, NSFW=001.
fn wallhaven_purity(values: Option<&[String]>) -> String {
    let Some(values) = values else {
        return "100".to_string();
    };
    if values.is_empty() {
        return "100".to_string();
    }

    let has = |name: &str| values.iter().any(|value| value.eq_ignore_ascii_case(name));
    let mut mask = String::with_capacity(3);
    mask.push(if has("sfw") { '1' } else { '0' });
    mask.push(if has("sketchy") { '1' } else { '0' });
    mask.push(if has("nsfw") { '1' } else { '0' });

    if mask == "000" {
        "100".to_string()
    } else {
        mask
    }
}

fn at_least_for(width: u32) -> String {
    let height = ((width as f64) * 9.0 / 16.0).round() as u32;
    format!("{width}x{}", height.max(1))
}

fn api_key_for<'a>(query: &'a SearchQuery, provider: &str) -> Option<&'a str> {
    if let Some(key) = query
        .api_keys
        .get(provider)
        .map(String::as_str)
        .map(str::trim)
        .filter(|key| !key.is_empty())
    {
        return Some(key);
    }
    if provider == "wallhaven" {
        return query
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty());
    }
    None
}

#[tauri::command]
async fn search_wallpapers(query: SearchQuery) -> Result<SearchResponse, String> {
    let _ = &query.per_page;
    search_impl(&query).await
}

async fn search_provider(
    provider: &str,
    query: &SearchQuery,
    page: u32,
) -> Result<SearchResponse, String> {
    match provider {
        "wallhaven" => search_wallhaven(query, page).await,
        "openverse" => search_openverse(query, page).await,
        "unsplash" => search_unsplash(query, page).await,
        "pexels" => search_pexels(query, page).await,
        "pixabay" => search_pixabay(query, page).await,
        other => Err(format!("Unknown provider: {other}")),
    }
}

async fn search_impl(query: &SearchQuery) -> Result<SearchResponse, String> {
    let page = query.page.unwrap_or(1).max(1);
    let mut requested: Vec<String> = Vec::new();
    for provider in &query.providers {
        let trimmed = provider.trim().to_ascii_lowercase();
        if !trimmed.is_empty() && !requested.contains(&trimmed) {
            requested.push(trimmed);
        }
    }
    if requested.is_empty() {
        requested.push("wallhaven".to_string());
    }

    let futures = requested.iter().map(|provider| {
        let provider = provider.clone();
        async move {
            let result = search_provider(&provider, query, page).await;
            (provider, result)
        }
    });
    let results = join_all(futures).await;

    let mut successes: Vec<SearchResponse> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for (_provider, result) in results {
        match result {
            Ok(response) => successes.push(response),
            Err(error) => {
                if !warnings.iter().any(|warning| warning == &error) {
                    warnings.push(error);
                }
            }
        }
    }

    if successes.is_empty() {
        if warnings.is_empty() {
            return Err("No providers selected".to_string());
        }
        return Err(warnings.join(" · "));
    }

    // Interleave providers so a mixed feed stays visually varied instead of
    // grouping every result from one source at the top.
    let longest = successes
        .iter()
        .map(|response| response.items.len())
        .max()
        .unwrap_or(0);
    let mut items: Vec<Wallpaper> = Vec::new();
    for index in 0..longest {
        for response in &successes {
            if let Some(item) = response.items.get(index) {
                items.push(item.clone());
            }
        }
    }

    let total = successes.iter().map(|response| response.total).sum();
    let has_more = successes.iter().any(|response| response.has_more);

    Ok(SearchResponse {
        items,
        page,
        has_more,
        total,
        warnings,
    })
}

async fn search_wallhaven(query: &SearchQuery, page: u32) -> Result<SearchResponse, String> {
    let sorting = match query.sort.as_deref().unwrap_or("relevance") {
        "latest" => "date_added",
        "popular" => "favorites",
        "random" => "random",
        "top" => "toplist",
        _ => "relevance",
    };

    // Wallhaven has three native categories: general (100), anime (010),
    // people (001). Every other mood is mapped to a tag search term on top of
    // the general category so results stay relevant.
    let (categories, mood_term) = match query.category.as_deref() {
        Some("anime") => ("010", None),
        Some("people") => ("001", None),
        Some("gaming") => ("111", Some("gaming")),
        Some("nature") => ("111", Some("nature")),
        Some("landscape") => ("111", Some("landscape")),
        Some("minimal") => ("111", Some("minimal")),
        Some("abstract") => ("111", Some("abstract")),
        Some("architecture") => ("111", Some("architecture")),
        Some("photography") => ("111", Some("photography")),
        Some("space") => ("111", Some("space")),
        Some("dark") => ("111", Some("dark")),
        Some("cyberpunk") => ("111", Some("cyberpunk")),
        Some("cars") => ("111", Some("cars")),
        Some("forest") => ("111", Some("forest")),
        Some("ocean") => ("111", Some("ocean")),
        Some("mountains") => ("111", Some("mountains")),
        Some("city") => ("111", Some("cityscape")),
        Some("neon") => ("111", Some("neon")),
        Some("flowers") => ("111", Some("flowers")),
        Some("animals") => ("111", Some("animals")),
        Some("fantasy") => ("111", Some("fantasy")),
        Some("scifi") => ("111", Some("sci-fi")),
        Some("retro") => ("111", Some("retro")),
        Some("aesthetic") => ("111", Some("aesthetic")),
        Some("lofi") => ("111", Some("lo-fi")),
        _ => ("111", None),
    };

    let mut request = client()?.get(format!("{WALLHAVEN_API}/search")).query(&[
        ("page", page.to_string()),
        ("purity", wallhaven_purity(query.purity.as_deref())),
        ("sorting", sorting.to_string()),
        ("categories", categories.to_string()),
    ]);

    if sorting == "toplist" {
        request = request.query(&[("topRange", "1M".to_string())]);
    }

    if sorting == "random" {
        if let Some(seed) = query
            .seed
            .as_deref()
            .map(str::trim)
            .filter(|seed| !seed.is_empty())
        {
            request = request.query(&[("seed", seed.to_string())]);
        }
    }

    let mut terms: Vec<String> = Vec::new();
    if let Some(term) = query
        .query
        .as_deref()
        .map(str::trim)
        .filter(|term| !term.is_empty())
    {
        terms.push(term.to_string());
    }
    if let Some(mood) = mood_term {
        terms.push(mood.to_string());
    }
    if !terms.is_empty() {
        request = request.query(&[("q", terms.join(" "))]);
    }

    if let Some(aspect) = query
        .aspect
        .as_deref()
        .map(str::trim)
        .filter(|aspect| !aspect.is_empty())
    {
        request = request.query(&[("ratios", aspect.replace(':', "x"))]);
    }

    if let Some(min_width) = query.min_width {
        request = request.query(&[("atleast", at_least_for(min_width))]);
    }

    let response = with_api_key(request, api_key_for(query, "wallhaven"))
        .send()
        .await
        .map_err(|error| format!("Wallhaven request failed: {error}"))?;

    if !response.status().is_success() {
        return Err(format!("Wallhaven returned HTTP {}", response.status()));
    }

    let payload: Value = response
        .json()
        .await
        .map_err(|error| format!("Wallhaven response was invalid: {error}"))?;

    let items = payload["data"]
        .as_array()
        .map(|entries| entries.iter().filter_map(to_wallpaper).collect::<Vec<_>>())
        .unwrap_or_default();

    let current = payload["meta"]["current_page"]
        .as_u64()
        .unwrap_or(page as u64) as u32;
    let last = payload["meta"]["last_page"]
        .as_u64()
        .unwrap_or(current as u64) as u32;
    let total = payload["meta"]["total"]
        .as_u64()
        .unwrap_or(items.len() as u64);

    Ok(SearchResponse {
        items,
        page: current,
        has_more: current < last,
        total,
        warnings: Vec::new(),
    })
}

fn openverse_to_wallpaper(value: &Value, query: &SearchQuery) -> Option<Wallpaper> {
    let raw_id = value["id"].as_str()?.to_string();
    let original = value["url"].as_str()?.to_string();
    let thumbnail = value["thumbnail"]
        .as_str()
        .filter(|thumb| !thumb.trim().is_empty())
        .unwrap_or(&original)
        .to_string();
    let width = value["width"].as_u64().unwrap_or(0) as u32;
    let height = value["height"].as_u64().unwrap_or(0) as u32;
    let (width, height) = safe_dimensions(width, height);
    let title = clean_title(
        value["title"].as_str().unwrap_or(""),
        format!("Openverse {}", &raw_id[..raw_id.len().min(8)]),
    );
    let category = query
        .category
        .clone()
        .or_else(|| value["category"].as_str().map(str::to_string))
        .unwrap_or_else(|| "photography".to_string());
    let provided_tags = value["tags"]
        .as_array()
        .map(|tags| {
            tags.iter()
                .filter_map(|tag| tag["name"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let source = value["foreign_landing_url"]
        .as_str()
        .or_else(|| value["detail_url"].as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://openverse.org/image/{raw_id}"));
    let normalized_tags = normalize_tags(provided_tags, &title, &category);

    Some(Wallpaper {
        id: format!("openverse-{raw_id}"),
        provider_id: "openverse".to_string(),
        title,
        description: value["description"].as_str().map(str::to_string),
        thumbnail_url: thumbnail.clone(),
        preview_url: thumbnail,
        original_url: original.clone(),
        width,
        height,
        file_size: value["filesize"].as_u64().unwrap_or(0),
        file_type: normalize_file_type(value["filetype"].as_str().unwrap_or(""), &original),
        author_name: value["creator"]
            .as_str()
            .filter(|creator| !creator.trim().is_empty())
            .unwrap_or("Unknown creator")
            .to_string(),
        source_url: source,
        colors: ensure_colors(Vec::new()),
        tags: normalized_tags,
        category,
    })
}

async fn search_openverse(query: &SearchQuery, page: u32) -> Result<SearchResponse, String> {
    let per_page = query.per_page.unwrap_or(24).clamp(1, 20);
    let term = effective_term(query);
    let mut request = client()?
        .get(format!("{OPENVERSE_API}/images/"))
        .query(&[
            ("page", page.to_string()),
            ("page_size", per_page.to_string()),
            ("mature", "false".to_string()),
        ]);

    if !term.is_empty() {
        request = request.query(&[("q", term)]);
    }

    let response = request
        .send()
        .await
        .map_err(|error| format!("Openverse request failed: {error}"))?;

    if !response.status().is_success() {
        return Err(format!("Openverse returned HTTP {}", response.status()));
    }

    let payload: Value = response
        .json()
        .await
        .map_err(|error| format!("Openverse response was invalid: {error}"))?;

    let items = payload["results"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| openverse_to_wallpaper(entry, query))
                .filter(|wallpaper| matches_filters(wallpaper, query))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let current = payload["page"].as_u64().unwrap_or(page as u64) as u32;
    let page_count = payload["page_count"].as_u64().unwrap_or(current as u64) as u32;
    let total = payload["result_count"]
        .as_u64()
        .unwrap_or(items.len() as u64);

    Ok(SearchResponse {
        items,
        page: current,
        has_more: current < page_count,
        total,
        warnings: Vec::new(),
    })
}

fn unsplash_to_wallpaper(value: &Value, query: &SearchQuery) -> Option<Wallpaper> {
    let raw_id = value["id"].as_str()?.to_string();
    let urls = &value["urls"];
    let thumb = urls["small"]
        .as_str()
        .or_else(|| urls["thumb"].as_str())
        .or_else(|| urls["regular"].as_str())?;
    let preview = urls["regular"].as_str().unwrap_or(thumb);
    let original = urls["full"]
        .as_str()
        .or_else(|| urls["raw"].as_str())
        .unwrap_or(preview);
    let width = value["width"].as_u64().unwrap_or(0) as u32;
    let height = value["height"].as_u64().unwrap_or(0) as u32;
    let (width, height) = safe_dimensions(width, height);
    let alt = value["alt_description"]
        .as_str()
        .or_else(|| value["description"].as_str())
        .unwrap_or("");
    let title = clean_title(alt, format!("Unsplash {raw_id}"));
    let category = query
        .category
        .clone()
        .unwrap_or_else(|| "photography".to_string());
    let provided_tags = value["tags"]
        .as_array()
        .map(|tags| {
            tags.iter()
                .filter_map(|tag| {
                    tag["title"]
                        .as_str()
                        .or_else(|| tag["name"].as_str())
                        .map(str::to_string)
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let color = value["color"].as_str().unwrap_or("").to_string();
    let source = value["links"]["html"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://unsplash.com/photos/{raw_id}"));

    Some(Wallpaper {
        id: format!("unsplash-{raw_id}"),
        provider_id: "unsplash".to_string(),
        title,
        description: value["description"].as_str().map(str::to_string),
        thumbnail_url: thumb.to_string(),
        preview_url: preview.to_string(),
        original_url: original.to_string(),
        width,
        height,
        file_size: 0,
        file_type: normalize_file_type("", original),
        author_name: value["user"]["name"]
            .as_str()
            .or_else(|| value["user"]["username"].as_str())
            .unwrap_or("Unknown photographer")
            .to_string(),
        source_url: source,
        colors: ensure_colors(vec![color]),
        tags: normalize_tags(provided_tags, alt, &category),
        category,
    })
}

async fn search_unsplash(query: &SearchQuery, page: u32) -> Result<SearchResponse, String> {
    let key = api_key_for(query, "unsplash").ok_or_else(|| {
        "Unsplash needs a free API key — add it in Settings → API Keys.".to_string()
    })?;
    let term = effective_term(query);
    let per_page = query.per_page.unwrap_or(24).clamp(1, 30);
    let sorting = query.sort.as_deref().unwrap_or("relevance");
    let searching = !term.is_empty();

    let mut request = if searching {
        client()?
            .get(format!("{UNSPLASH_API}/search/photos"))
            .query(&[
                ("query", term),
                ("page", page.to_string()),
                ("per_page", per_page.to_string()),
            ])
    } else {
        client()?.get(format!("{UNSPLASH_API}/photos")).query(&[
            ("page", page.to_string()),
            ("per_page", per_page.to_string()),
        ])
    };

    if searching {
        let order = match sorting {
            "latest" => "latest",
            "popular" => "popular",
            _ => "relevant",
        };
        request = request.query(&[("order_by", order.to_string())]);
    } else {
        let order = match sorting {
            "popular" => "popular",
            _ => "latest",
        };
        request = request.query(&[("order_by", order.to_string())]);
    }

    if let Some(orientation) = orientation_for(query.aspect.as_deref()) {
        request = request.query(&[("orientation", orientation.to_string())]);
    }

    let response = request
        .header("Authorization", format!("Client-ID {key}"))
        .header("Accept-Version", "v1")
        .send()
        .await
        .map_err(|error| format!("Unsplash request failed: {error}"))?;

    if !response.status().is_success() {
        return Err(format!("Unsplash returned HTTP {}", response.status()));
    }

    let payload: Value = response
        .json()
        .await
        .map_err(|error| format!("Unsplash response was invalid: {error}"))?;

    let raw_items = if searching {
        payload["results"].as_array().cloned().unwrap_or_default()
    } else {
        payload.as_array().cloned().unwrap_or_default()
    };

    let items = raw_items
        .iter()
        .filter_map(|entry| unsplash_to_wallpaper(entry, query))
        .filter(|wallpaper| matches_filters(wallpaper, query))
        .collect::<Vec<_>>();

    let (has_more, total) = if searching {
        let last = payload["total_pages"].as_u64().unwrap_or(page as u64) as u32;
        (
            page < last,
            payload["total"].as_u64().unwrap_or(items.len() as u64),
        )
    } else {
        let more = raw_items.len() >= per_page as usize;
        let total = if more {
            (page as u64) * per_page as u64 + per_page as u64
        } else {
            (page as u64 - 1) * per_page as u64 + raw_items.len() as u64
        };
        (more, total)
    };

    Ok(SearchResponse {
        items,
        page,
        has_more,
        total,
        warnings: Vec::new(),
    })
}

fn pexels_to_wallpaper(value: &Value, query: &SearchQuery) -> Option<Wallpaper> {
    let raw_id = value["id"]
        .as_u64()
        .map(|id| id.to_string())
        .or_else(|| value["id"].as_str().map(str::to_string))?;
    let src = &value["src"];
    let thumb = src["medium"]
        .as_str()
        .or_else(|| src["small"].as_str())
        .or_else(|| src["tiny"].as_str())?;
    let preview = src["large"]
        .as_str()
        .or_else(|| src["large2x"].as_str())
        .unwrap_or(thumb);
    let original = src["original"]
        .as_str()
        .or_else(|| src["large2x"].as_str())
        .unwrap_or(preview);
    let width = value["width"].as_u64().unwrap_or(0) as u32;
    let height = value["height"].as_u64().unwrap_or(0) as u32;
    let (width, height) = safe_dimensions(width, height);
    let alt = value["alt"].as_str().unwrap_or("");
    let title = clean_title(alt, format!("Pexels {raw_id}"));
    let category = query
        .category
        .clone()
        .unwrap_or_else(|| "photography".to_string());
    let color = value["avg_color"].as_str().unwrap_or("").to_string();

    Some(Wallpaper {
        id: format!("pexels-{raw_id}"),
        provider_id: "pexels".to_string(),
        title,
        description: None,
        thumbnail_url: thumb.to_string(),
        preview_url: preview.to_string(),
        original_url: original.to_string(),
        width,
        height,
        file_size: 0,
        file_type: normalize_file_type("", original),
        author_name: value["photographer"]
            .as_str()
            .unwrap_or("Unknown photographer")
            .to_string(),
        source_url: value["url"]
            .as_str()
            .unwrap_or("https://www.pexels.com")
            .to_string(),
        colors: ensure_colors(vec![color]),
        tags: normalize_tags(Vec::new(), alt, &category),
        category,
    })
}

async fn search_pexels(query: &SearchQuery, page: u32) -> Result<SearchResponse, String> {
    let key = api_key_for(query, "pexels").ok_or_else(|| {
        "Pexels needs a free API key — add it in Settings → API Keys.".to_string()
    })?;
    let term = effective_term(query);
    let per_page = query.per_page.unwrap_or(24).clamp(1, 80);
    let searching = !term.is_empty();

    let mut request = if searching {
        client()?
            .get(format!("{PEXELS_API}/search"))
            .query(&[("query", term)])
    } else {
        client()?.get(format!("{PEXELS_API}/curated"))
    };
    request = request.query(&[
        ("page", page.to_string()),
        ("per_page", per_page.to_string()),
    ]);
    if let Some(orientation) = orientation_for(query.aspect.as_deref()) {
        request = request.query(&[("orientation", orientation.to_string())]);
    }

    let response = request
        .header("Authorization", key)
        .send()
        .await
        .map_err(|error| format!("Pexels request failed: {error}"))?;

    if !response.status().is_success() {
        return Err(format!("Pexels returned HTTP {}", response.status()));
    }

    let payload: Value = response
        .json()
        .await
        .map_err(|error| format!("Pexels response was invalid: {error}"))?;

    let items = payload["photos"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| pexels_to_wallpaper(entry, query))
                .filter(|wallpaper| matches_filters(wallpaper, query))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let has_next = payload["next_page"].as_u64().is_some();
    let total = payload["total_results"]
        .as_u64()
        .or_else(|| payload["total"].as_u64())
        .unwrap_or_else(|| (page as u64) * per_page as u64);

    Ok(SearchResponse {
        items,
        page,
        has_more: has_next,
        total,
        warnings: Vec::new(),
    })
}

fn pixabay_to_wallpaper(value: &Value, query: &SearchQuery) -> Option<Wallpaper> {
    let raw_id = value["id"]
        .as_u64()
        .map(|id| id.to_string())
        .or_else(|| value["id"].as_str().map(str::to_string))?;
    let thumb = value["webformatURL"]
        .as_str()
        .or_else(|| value["previewURL"].as_str())?;
    let original = value["largeImageURL"]
        .as_str()
        .or_else(|| value["webformatURL"].as_str())
        .unwrap_or(thumb);
    let width = value["imageWidth"].as_u64().unwrap_or(0) as u32;
    let height = value["imageHeight"].as_u64().unwrap_or(0) as u32;
    let (width, height) = safe_dimensions(width, height);
    let tags_raw = value["tags"].as_str().unwrap_or("");
    let title = tags_raw
        .split(',')
        .map(str::trim)
        .find(|tag| !tag.is_empty())
        .map(|tag| capitalize(tag))
        .unwrap_or_else(|| format!("Pixabay {raw_id}"));
    let category = query
        .category
        .clone()
        .unwrap_or_else(|| "photography".to_string());
    let provided_tags = if tags_raw.trim().is_empty() {
        Vec::new()
    } else {
        vec![tags_raw.to_string()]
    };

    Some(Wallpaper {
        id: format!("pixabay-{raw_id}"),
        provider_id: "pixabay".to_string(),
        title,
        description: None,
        thumbnail_url: thumb.to_string(),
        preview_url: original.to_string(),
        original_url: original.to_string(),
        width,
        height,
        file_size: 0,
        file_type: normalize_file_type("", original),
        author_name: value["user"].as_str().unwrap_or("Unknown creator").to_string(),
        source_url: value["pageURL"]
            .as_str()
            .unwrap_or("https://pixabay.com")
            .to_string(),
        colors: ensure_colors(Vec::new()),
        tags: normalize_tags(provided_tags, tags_raw, &category),
        category,
    })
}

async fn search_pixabay(query: &SearchQuery, page: u32) -> Result<SearchResponse, String> {
    let key = api_key_for(query, "pixabay").ok_or_else(|| {
        "Pixabay needs a free API key — add it in Settings → API Keys.".to_string()
    })?;
    let term = effective_term(query);
    let per_page = query.per_page.unwrap_or(24).clamp(3, 200);
    let sorting = query.sort.as_deref().unwrap_or("relevance");

    let mut request = client()?.get(PIXABAY_API).query(&[
        ("key", key.to_string()),
        ("page", page.to_string()),
        ("per_page", per_page.to_string()),
        ("image_type", "photo".to_string()),
        ("safesearch", "true".to_string()),
    ]);
    if !term.is_empty() {
        request = request.query(&[("q", term)]);
    }
    match sorting {
        "latest" => request = request.query(&[("order", "latest".to_string())]),
        "popular" | "random" => request = request.query(&[("order", "popular".to_string())]),
        _ => {}
    }

    let response = request
        .send()
        .await
        .map_err(|error| format!("Pixabay request failed: {error}"))?;

    if !response.status().is_success() {
        return Err(format!("Pixabay returned HTTP {}", response.status()));
    }

    let payload: Value = response
        .json()
        .await
        .map_err(|error| format!("Pixabay response was invalid: {error}"))?;

    let items = payload["hits"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| pixabay_to_wallpaper(entry, query))
                .filter(|wallpaper| matches_filters(wallpaper, query))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let total = payload["totalHits"]
        .as_u64()
        .unwrap_or(items.len() as u64);
    let has_more = (page as u64) * per_page as u64 <= total;

    Ok(SearchResponse {
        items,
        page,
        has_more,
        total,
        warnings: Vec::new(),
    })
}

#[tauri::command]
async fn get_featured_wallpapers() -> Result<Vec<Wallpaper>, String> {
    let query = SearchQuery {
        query: None,
        providers: vec!["wallhaven".to_string()],
        category: None,
        sort: Some("top".to_string()),
        aspect: None,
        min_width: Some(1920),
        purity: Some(vec!["sfw".to_string()]),
        seed: None,
        api_key: None,
        api_keys: HashMap::new(),
        page: Some(1),
        per_page: None,
    };

    let response = search_impl(&query).await?;
    Ok(response.items)
}

#[tauri::command]
async fn get_wallpaper_details(
    provider_id: String,
    wallpaper_id: String,
    api_key: Option<String>,
) -> Result<Wallpaper, String> {
    if provider_id != "wallhaven" {
        return Err(format!(
            "Native details are not wired for provider {provider_id}; use the data returned by search."
        ));
    }

    let request = client()?.get(format!("{WALLHAVEN_API}/w/{wallpaper_id}"));
    let response = with_api_key(request, api_key.as_deref())
        .send()
        .await
        .map_err(|error| error.to_string())?;

    if !response.status().is_success() {
        return Err(format!("Wallhaven returned HTTP {}", response.status()));
    }

    let payload: Value = response.json().await.map_err(|error| error.to_string())?;
    to_wallpaper(&payload["data"]).ok_or_else(|| "Wallpaper not found".to_string())
}

#[tauri::command]
fn get_available_providers() -> Vec<ProviderInfo> {
    vec![
        ProviderInfo {
            id: "wallhaven",
            name: "Wallhaven",
            enabled: true,
            implemented: true,
        },
        ProviderInfo {
            id: "openverse",
            name: "Openverse",
            enabled: true,
            implemented: true,
        },
        ProviderInfo {
            id: "unsplash",
            name: "Unsplash",
            enabled: true,
            implemented: true,
        },
        ProviderInfo {
            id: "pexels",
            name: "Pexels",
            enabled: true,
            implemented: true,
        },
        ProviderInfo {
            id: "pixabay",
            name: "Pixabay",
            enabled: true,
            implemented: true,
        },
    ]
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadProgress {
    id: String,
    downloaded_bytes: u64,
    total_bytes: u64,
    speed: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadCompleted {
    id: String,
    path: String,
    bytes: u64,
}

fn sanitize_file_name(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("wallpaper.jpg");

    let cleaned: String = base
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | ' ') {
                character
            } else {
                '_'
            }
        })
        .collect();

    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "wallpaper.jpg".to_string()
    } else {
        trimmed.to_string()
    }
}

fn unique_target(directory: &Path, file_name: &str) -> PathBuf {
    let candidate = directory.join(file_name);
    if !candidate.exists() {
        return candidate;
    }

    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("wallpaper");
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("jpg");

    for index in 1..10_000 {
        let next = directory.join(format!("{stem} ({index}).{extension}"));
        if !next.exists() {
            return next;
        }
    }

    candidate
}

fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .map(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" | "avif"
            )
        })
        .unwrap_or(false)
}

/// Looks for a wallpaper that is already saved in the chosen download folder so
/// clicking download again does not create a duplicate copy.
#[tauri::command]
fn find_downloaded_wallpaper(
    download_dir: String,
    file_name: String,
    wallpaper_id: String,
) -> Result<Option<String>, String> {
    let directory = PathBuf::from(&download_dir);
    if !directory.is_dir() {
        return Ok(None);
    }

    // Exact template match first (also covers templates without {wallpaper_id}).
    if !file_name.trim().is_empty() {
        let exact = directory.join(sanitize_file_name(&file_name));
        if exact.is_file() {
            return Ok(Some(exact.to_string_lossy().to_string()));
        }
    }

    // Then look for the provider id anywhere in the name, which catches files
    // manually renamed with a " (1)" suffix or saved with an older template.
    let needle = wallpaper_id.trim().to_ascii_lowercase();
    if needle.len() < 4 {
        return Ok(None);
    }

    let entries = std::fs::read_dir(&directory)
        .map_err(|error| format!("Could not read download folder: {error}"))?;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !is_image_file(&path) {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name.contains(&needle) {
            return Ok(Some(path.to_string_lossy().to_string()));
        }
    }

    Ok(None)
}

// ── Download control ────────────────────────────────────────────────────────
//
// Every native transfer owns a small state cell so pause, resume and cancel can
// reach into the streaming loop that runs inside its own command future.

const TRANSFER_RUNNING: u8 = 0;
const TRANSFER_PAUSED: u8 = 1;
const TRANSFER_CANCELLED: u8 = 2;

#[derive(Default)]
struct DownloadRegistry {
    controls: Mutex<HashMap<String, Arc<AtomicU8>>>,
}

impl DownloadRegistry {
    /// Register a transfer, resetting any stale state from a previous attempt.
    fn register(&self, id: &str) -> Arc<AtomicU8> {
        let mut controls = self.controls.lock().expect("download registry poisoned");
        let control = controls
            .entry(id.to_string())
            .or_insert_with(|| Arc::new(AtomicU8::new(TRANSFER_RUNNING)));
        control.store(TRANSFER_RUNNING, Ordering::Relaxed);
        control.clone()
    }

    fn control(&self, id: &str) -> Option<Arc<AtomicU8>> {
        self.controls
            .lock()
            .expect("download registry poisoned")
            .get(id)
            .cloned()
    }

    fn remove(&self, id: &str) {
        self.controls
            .lock()
            .expect("download registry poisoned")
            .remove(id);
    }
}

/// Removes the registry entry no matter how the transfer function exits.
struct TransferGuard<'a> {
    registry: &'a DownloadRegistry,
    id: String,
}

impl Drop for TransferGuard<'_> {
    fn drop(&mut self) {
        self.registry.remove(&self.id);
    }
}

#[tauri::command]
fn pause_download(registry: tauri::State<'_, DownloadRegistry>, id: String) -> bool {
    match registry.control(&id) {
        Some(control) => {
            if control.load(Ordering::Relaxed) == TRANSFER_RUNNING {
                control.store(TRANSFER_PAUSED, Ordering::Relaxed);
            }
            true
        }
        None => false,
    }
}

#[tauri::command]
fn resume_download(registry: tauri::State<'_, DownloadRegistry>, id: String) -> bool {
    match registry.control(&id) {
        Some(control) => {
            if control.load(Ordering::Relaxed) == TRANSFER_PAUSED {
                control.store(TRANSFER_RUNNING, Ordering::Relaxed);
            }
            true
        }
        None => false,
    }
}

#[tauri::command]
fn cancel_download(registry: tauri::State<'_, DownloadRegistry>, id: String) -> bool {
    match registry.control(&id) {
        Some(control) => {
            control.store(TRANSFER_CANCELLED, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

#[tauri::command]
async fn download_wallpaper(
    app: AppHandle,
    registry: tauri::State<'_, DownloadRegistry>,
    id: String,
    url: String,
    file_name: String,
    download_dir: String,
    duplicate_handling: Option<String>,
) -> Result<String, String> {
    let directory = PathBuf::from(&download_dir);
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not create download folder: {error}"))?;

    let safe_name = sanitize_file_name(&file_name);
    let handling = duplicate_handling.unwrap_or_else(|| "skip".to_string());

    let target = match handling.as_str() {
        "skip" => {
            let candidate = directory.join(&safe_name);
            if candidate.exists() {
                return Ok(candidate.to_string_lossy().to_string());
            }
            candidate
        }
        "overwrite" => directory.join(&safe_name),
        _ => unique_target(&directory, &safe_name),
    };

    // Stream into a `.part` file so a cancelled or interrupted transfer never
    // leaves something that looks like a finished wallpaper behind.
    let mut part_os = target.clone().into_os_string();
    part_os.push(".part");
    let part = PathBuf::from(part_os);

    let control = registry.register(&id);
    let _guard = TransferGuard {
        registry: &registry,
        id: id.clone(),
    };

    let response = client()?
        .get(&url)
        .send()
        .await
        .map_err(|error| format!("Download request failed: {error}"))?;

    if !response.status().is_success() {
        return Err(format!("Image host returned HTTP {}", response.status()));
    }

    let total = response.content_length().unwrap_or(0);
    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|error| format!("Could not create file: {error}"))?;

    let stream = response.bytes_stream();
    tokio::pin!(stream);
    let mut downloaded: u64 = 0;
    let mut last_emit: u64 = 0;
    let started = std::time::Instant::now();

    app.emit(
        "download:progress",
        DownloadProgress {
            id: id.clone(),
            downloaded_bytes: 0,
            total_bytes: total,
            speed: 0,
        },
    )
    .ok();

    loop {
        match control.load(Ordering::Relaxed) {
            TRANSFER_CANCELLED => {
                drop(file);
                let _ = tokio::fs::remove_file(&part).await;
                return Err("cancelled".to_string());
            }
            TRANSFER_PAUSED => {
                // Keep the connection open but stop pulling bytes. The timer
                // also makes pause/cancel responsive on a stalled transfer.
                file.flush().await.ok();
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                continue;
            }
            _ => {}
        }

        let next = tokio::select! {
            next = stream.next() => next,
            _ = tokio::time::sleep(std::time::Duration::from_millis(120)) => continue,
        };

        let Some(chunk) = next else {
            break;
        };
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(error) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part).await;
                return Err(format!("Transfer interrupted: {error}"));
            }
        };

        if let Err(error) = file.write_all(&chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&part).await;
            return Err(format!("Could not write file: {error}"));
        }
        downloaded += chunk.len() as u64;

        if downloaded - last_emit >= 262_144 || downloaded == total {
            last_emit = downloaded;
            let seconds = started.elapsed().as_secs_f64().max(0.001);
            app.emit(
                "download:progress",
                DownloadProgress {
                    id: id.clone(),
                    downloaded_bytes: downloaded,
                    total_bytes: total.max(downloaded),
                    speed: (downloaded as f64 / seconds) as u64,
                },
            )
            .ok();
        }
    }

    if let Err(error) = file.flush().await {
        drop(file);
        let _ = tokio::fs::remove_file(&part).await;
        return Err(format!("Could not flush file: {error}"));
    }
    drop(file);

    // A last cancel check closes the window between the final byte and rename.
    if control.load(Ordering::Relaxed) == TRANSFER_CANCELLED {
        let _ = tokio::fs::remove_file(&part).await;
        return Err("cancelled".to_string());
    }

    if let Err(error) = tokio::fs::rename(&part, &target).await {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(format!("Could not finalize file: {error}"));
    }

    let path = target.to_string_lossy().to_string();
    app.emit(
        "download:completed",
        DownloadCompleted {
            id,
            path: path.clone(),
            bytes: downloaded,
        },
    )
    .ok();

    Ok(path)
}

// ── Update checker ──────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub available: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_url: String,
    pub release_notes: String,
    pub published_at: String,
}

fn current_version() -> String {
    // tauri-build injects CARGO_PKG_VERSION which matches tauri.conf.json
    env!("CARGO_PKG_VERSION").to_string()
}

/// Strip a leading "v" so "v0.2.0" == "0.2.0".
fn strip_v(tag: &str) -> &str {
    tag.strip_prefix('v').unwrap_or(tag)
}

/// Returns true when `latest` is strictly newer than `current`.
/// Compares semver numerically (major.minor.patch). Falls back to string
/// inequality so a non-semver tag still triggers an update notice.
fn is_newer(current: &str, latest: &str) -> bool {
    let parse = |s: &str| -> Option<(u64, u64, u64)> {
        let mut parts = s.splitn(3, '.');
        Some((
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
            parts.next()?.split('-').next()?.parse().ok()?,
        ))
    };

    match (parse(strip_v(current)), parse(strip_v(latest))) {
        (Some(c), Some(l)) => l > c,
        _ => strip_v(latest) != strip_v(current),
    }
}

#[tauri::command]
async fn check_update() -> Result<UpdateInfo, String> {
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let response = client()?
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    if response.status() == 404 {
        // No release published yet
        let current = current_version();
        return Ok(UpdateInfo {
            available: false,
            current_version: current.clone(),
            latest_version: current,
            release_url: format!("https://github.com/{GITHUB_REPO}/releases"),
            release_notes: String::new(),
            published_at: String::new(),
        });
    }

    if !response.status().is_success() {
        return Err(format!("GitHub API returned HTTP {}", response.status()));
    }

    let payload: Value = response.json().await.map_err(|e| e.to_string())?;

    let tag = payload["tag_name"].as_str().unwrap_or("0.0.0").to_string();
    let release_url = payload["html_url"]
        .as_str()
        .unwrap_or(&format!("https://github.com/{GITHUB_REPO}/releases"))
        .to_string();
    let release_notes = payload["body"].as_str().unwrap_or("").to_string();
    let published_at = payload["published_at"].as_str().unwrap_or("").to_string();
    let current = current_version();
    let available = is_newer(&current, &tag);

    Ok(UpdateInfo {
        available,
        current_version: current,
        latest_version: strip_v(&tag).to_string(),
        release_url,
        release_notes,
        published_at,
    })
}

// ── Platform integration ─────────────────────────────────────────────────────

/// Default download folder for the current platform. Windows keeps the
/// original public Pictures path; Linux and macOS resolve the user's Pictures
/// directory through the XDG/OS directory APIs.
#[tauri::command]
fn default_download_dir(app: AppHandle) -> Result<String, String> {
    if cfg!(target_os = "windows") {
        return Ok("C:\\Users\\Public\\Pictures\\Wallflow".to_string());
    }

    let resolver = app.path();
    let base = resolver
        .picture_dir()
        .or_else(|_| resolver.home_dir().map(|home| home.join("Pictures")))
        .map_err(|error| format!("Could not resolve pictures directory: {error}"))?;

    Ok(base.join("Wallflow").to_string_lossy().to_string())
}

/// The Tauri updater can replace AppImage builds in place on Linux. Users who
/// installed a .deb or .rpm package update through the release page instead.
#[tauri::command]
fn supports_self_update() -> bool {
    if cfg!(target_os = "linux") {
        std::env::var_os("APPIMAGE").is_some()
    } else {
        true
    }
}

// ── Open download directory ──────────────────────────────────────────────────

#[tauri::command]
fn open_download_directory(path: String) -> Result<(), String> {
    if !Path::new(&path).exists() {
        std::fs::create_dir_all(&path)
            .map_err(|error| format!("Could not create download folder: {error}"))?;
    }

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&path)
            .spawn()
            .map_err(|error| error.to_string())?;
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .map_err(|error| error.to_string())?;
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|error| error.to_string())?;
    }

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(DownloadRegistry::default())
        .invoke_handler(tauri::generate_handler![
            search_wallpapers,
            get_featured_wallpapers,
            get_wallpaper_details,
            get_available_providers,
            find_downloaded_wallpaper,
            download_wallpaper,
            pause_download,
            resume_download,
            cancel_download,
            open_download_directory,
            default_download_dir,
            supports_self_update,
            check_update
        ])
        .run(tauri::generate_context!())
        .expect("error while running Wallflow");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn purity_masks_follow_wallhaven_bits() {
        assert_eq!(wallhaven_purity(None), "100");
        assert_eq!(wallhaven_purity(Some(&[])), "100");
        assert_eq!(wallhaven_purity(Some(&owned(&["SFW", "sketchy"]))), "110");
        assert_eq!(wallhaven_purity(Some(&owned(&["nsfw"]))), "001");
        // Unknown labels must never produce the empty "000" mask.
        assert_eq!(wallhaven_purity(Some(&owned(&["unknown"]))), "100");
    }

    #[test]
    fn minimum_width_maps_to_a_16_by_9_bound() {
        assert_eq!(at_least_for(1920), "1920x1080");
        assert_eq!(at_least_for(2560), "2560x1440");
        assert_eq!(at_least_for(1), "1x1");
    }

    #[test]
    fn newer_versions_compare_numerically() {
        assert!(is_newer("0.1.0", "0.1.1"));
        assert!(is_newer("0.1.0", "v0.2.0"));
        assert!(is_newer("0.9.9", "1.0.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.2.0", "0.1.9"));
        // Non-semver tags still surface an update instead of hiding it.
        assert!(is_newer("0.1.0", "nightly"));
        assert_eq!(strip_v("v0.1.0"), "0.1.0");
    }

    #[test]
    fn file_names_are_sanitized() {
        assert_eq!(sanitize_file_name("../evil name?.jpg"), "evil name_.jpg");
        assert_eq!(
            sanitize_file_name("wallhaven_abc123_3840x2160.jpg"),
            "wallhaven_abc123_3840x2160.jpg"
        );
        assert_eq!(sanitize_file_name(""), "wallpaper.jpg");
    }

    #[test]
    fn preview_uses_the_full_original_file() {
        let value = serde_json::json!({
            "id": "9oe8yd",
            "resolution": "3840x1634",
            "path": "https://w.wallhaven.cc/full/9o/wallhaven-9oe8yd.jpg",
            "thumbs": {
                "large": "https://th.wallhaven.cc/lg/9o/9oe8yd.jpg",
                "original": "https://th.wallhaven.cc/orig/9o/9oe8yd.jpg"
            }
        });

        let wallpaper = to_wallpaper(&value).expect("wallpaper should parse");
        // The modal renders original_url, which is the real 1080p+ image.
        assert_eq!(
            wallpaper.original_url,
            "https://w.wallhaven.cc/full/9o/wallhaven-9oe8yd.jpg"
        );
        // Grid tiles and hover prefetch stay on the cheap thumbnail.
        assert_eq!(
            wallpaper.preview_url,
            "https://th.wallhaven.cc/lg/9o/9oe8yd.jpg"
        );
        assert_eq!(
            wallpaper.thumbnail_url,
            "https://th.wallhaven.cc/lg/9o/9oe8yd.jpg"
        );
    }

    #[test]
    fn existing_downloads_are_found_in_the_folder() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("wallflow-lookup-{unique}"));
        std::fs::create_dir_all(&directory).unwrap();

        let saved = directory.join("wallhaven_9oe8yd_3840x1634 (1).jpg");
        std::fs::write(&saved, b"wallpaper").unwrap();

        let found = find_downloaded_wallpaper(
            directory.to_string_lossy().to_string(),
            "wallhaven_9oe8yd_3840x1634.jpg".to_string(),
            "9oe8yd".to_string(),
        )
        .unwrap();
        assert_eq!(found, Some(saved.to_string_lossy().to_string()));

        let missing = find_downloaded_wallpaper(
            directory.to_string_lossy().to_string(),
            "wallhaven_zzzzzz_1920x1080.jpg".to_string(),
            "zzzzzz".to_string(),
        )
        .unwrap();
        assert!(missing.is_none());

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn registry_tracks_and_clears_transfers() {
        let registry = DownloadRegistry::default();
        assert!(registry.control("task-1").is_none());

        let control = registry.register("task-1");
        assert_eq!(control.load(Ordering::Relaxed), TRANSFER_RUNNING);

        control.store(TRANSFER_PAUSED, Ordering::Relaxed);
        assert_eq!(
            registry.control("task-1").unwrap().load(Ordering::Relaxed),
            TRANSFER_PAUSED
        );

        // A retry reuses the id but must start from a clean running state.
        let retried = registry.register("task-1");
        assert_eq!(retried.load(Ordering::Relaxed), TRANSFER_RUNNING);

        registry.remove("task-1");
        assert!(registry.control("task-1").is_none());
    }
}
