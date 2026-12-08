use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NhentaiRelation {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NhentaiGallery {
    pub id: Option<String>,
    pub title: String,
    pub cover_url: String,
    pub gallery_url: String,
    pub images: Vec<String>,
    pub tags: Vec<String>,
    pub artists: Vec<String>,
    pub groups: Vec<String>,
    pub parodies: Vec<String>,
    pub characters: Vec<String>,
    pub languages: Vec<String>,
    pub categories: Vec<String>,
    pub pages: Option<u32>,
    pub people_ids: Vec<String>,
    pub tag_ids: Vec<String>,
    pub people_details: Vec<NhentaiRelation>,
    pub tag_details: Vec<NhentaiRelation>,
    pub parody_details: Vec<NhentaiRelation>,
}

pub fn build_search_url(
    search: &str,
    page: Option<u32>,
    custom_search_params: Option<&str>,
) -> Option<String> {
    let trimmed = search.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut query = trimmed.to_string();
    if let Some(params) = custom_search_params {
        let params = params.trim();
        if !params.is_empty() {
            query.push(' ');
            query.push_str(params);
        }
    }
    let mut url = format!(
        "https://nhentai.net/api/v2/search?query={}",
        encode_query_component(&query)
    );
    if let Some(p) = page {
        if p > 1 {
            url.push_str(&format!("&page={p}"));
        }
    }
    Some(url)
}

/// One page of `/api/v2/search`: its galleries and the next page, if any.
#[derive(Debug, Default)]
pub struct SearchPage {
    pub galleries: Vec<NhentaiGallery>,
    pub next_page: Option<u32>,
}

#[derive(Deserialize)]
struct ApiSearch {
    #[serde(default)]
    result: Vec<ApiSearchGallery>,
    #[serde(default)]
    num_pages: u32,
}

#[derive(Deserialize)]
struct ApiSearchGallery {
    id: u64,
    english_title: Option<String>,
    japanese_title: Option<String>,
    #[serde(default)]
    thumbnail: String,
    num_pages: Option<u32>,
}

/// Reads a page of `/api/v2/search`. A result without a thumbnail is skipped,
/// as it has nothing to show or download.
pub fn parse_search_api_json(json: &str, current_page: u32) -> Option<SearchPage> {
    let api: ApiSearch = serde_json::from_str(json).ok()?;
    let galleries: Vec<NhentaiGallery> = api
        .result
        .into_iter()
        .filter_map(|item| {
            let cover_url = api_asset_url("https://t.nhentai.net", &item.thumbnail);
            if cover_url.is_empty() {
                return None;
            }
            let gallery_id = item.id.to_string();
            let title = [item.english_title, item.japanese_title]
                .into_iter()
                .flatten()
                .map(|value| clean_title(&value))
                .find(|value| !value.is_empty())
                .unwrap_or_else(|| format!("nhentai {gallery_id}"));
            Some(NhentaiGallery {
                id: Some(gallery_id.clone()),
                title,
                cover_url: cover_url.clone(),
                gallery_url: build_gallery_url(&gallery_id),
                images: vec![cover_url],
                pages: item.num_pages,
                ..Default::default()
            })
        })
        .collect();
    let next_page =
        (!galleries.is_empty() && current_page < api.num_pages).then_some(current_page + 1);
    Some(SearchPage {
        galleries,
        next_page,
    })
}

pub fn build_gallery_url(gallery_id: &str) -> String {
    format!("https://nhentai.net/g/{gallery_id}/")
}

pub fn parse_relation_search_term(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let without_prefix = trimmed.strip_prefix("nhentai-").or_else(|| {
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("nhentai-") {
            Some(&trimmed["nhentai-".len()..])
        } else {
            None
        }
    })?;

    let (category, slug) = without_prefix.split_once(':')?;
    let slug = slug.trim();
    if slug.is_empty() {
        return None;
    }

    let category_lower = category.to_ascii_lowercase();
    let search_category = match category_lower.as_str() {
        "tags" => "tag",
        "artist" => "artist",
        "group" => "group",
        "parody" => "parody",
        "character" => "character",
        "language" => "language",
        "category" => "category",
        _ => return None,
    };

    Some(format!("{search_category}:{slug}"))
}

pub fn parse_lookup_gallery_id(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    if let Some(id) = lower.strip_prefix("nhentai:") {
        if is_valid_gallery_id(id) {
            return Some(id.to_string());
        }
    }

    extract_gallery_id(trimmed)
}

pub fn parse_gallery_html(html: &str, gallery_id: &str) -> Option<NhentaiGallery> {
    let document = Html::parse_document(html);

    let title = parse_gallery_title(&document);
    let cover_url = parse_gallery_cover_url(&document);
    let tag_buckets = parse_tag_buckets(&document);

    let mut images = parse_script_image_urls(&document).unwrap_or_default();
    if images.is_empty() {
        images = parse_thumbnail_image_urls(&document);
    }

    if images.is_empty() && !cover_url.is_empty() {
        images.push(cover_url.clone());
    }

    let images = deduplicate_strings(images);
    let resolved_cover = if !cover_url.is_empty() {
        cover_url
    } else {
        images.first().cloned().unwrap_or_default()
    };

    let title = if title.is_empty() {
        format!("nhentai {gallery_id}")
    } else {
        title
    };

    let image_pages = u32::try_from(images.len()).ok().filter(|count| *count > 0);
    let pages = tag_buckets.pages.or(image_pages);

    Some(NhentaiGallery {
        id: Some(gallery_id.to_string()),
        title,
        cover_url: resolved_cover,
        gallery_url: build_gallery_url(gallery_id),
        images,
        tags: tag_buckets.tags,
        artists: tag_buckets.artists,
        groups: tag_buckets.groups,
        parodies: tag_buckets.parodies,
        characters: tag_buckets.characters,
        languages: tag_buckets.languages,
        categories: tag_buckets.categories,
        pages,
        people_ids: tag_buckets.people_ids,
        tag_ids: tag_buckets.tag_ids,
        people_details: tag_buckets.people_details,
        tag_details: tag_buckets.tag_details,
        parody_details: tag_buckets.parody_details,
    })
}

#[derive(Deserialize)]
struct ApiGallery {
    id: u64,
    title: ApiTitle,
    cover: ApiImage,
    #[serde(default)]
    pages: Vec<ApiPage>,
    #[serde(default)]
    tags: Vec<ApiTag>,
    num_pages: Option<u32>,
}

#[derive(Deserialize)]
struct ApiTitle {
    #[serde(default)]
    english: String,
    #[serde(default)]
    pretty: String,
    japanese: Option<String>,
}

#[derive(Deserialize)]
struct ApiImage {
    #[serde(default)]
    path: String,
}

#[derive(Deserialize)]
struct ApiPage {
    number: u32,
    #[serde(default)]
    path: String,
}

#[derive(Deserialize)]
struct ApiTag {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    slug: String,
}

pub fn parse_gallery_api_json(json: &str) -> Option<NhentaiGallery> {
    let api: ApiGallery = serde_json::from_str(json).ok()?;
    let gallery_id = api.id.to_string();

    let title = [&api.title.english, &api.title.pretty]
        .into_iter()
        .find(|value| !value.trim().is_empty())
        .cloned()
        .or_else(|| api.title.japanese.filter(|value| !value.trim().is_empty()))
        .map(|value| clean_title(&value))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| format!("nhentai {gallery_id}"));

    let cover_url = api_asset_url("https://t.nhentai.net", &api.cover.path);
    let mut pages = api.pages;
    pages.sort_by_key(|page| page.number);
    let mut images = pages
        .into_iter()
        .map(|page| api_asset_url("https://i.nhentai.net", &page.path))
        .filter(|url| !url.is_empty())
        .collect::<Vec<_>>();
    images = deduplicate_strings(images);
    if images.is_empty() && !cover_url.is_empty() {
        images.push(cover_url.clone());
    }

    let mut buckets = TagBuckets::default();
    for tag in api.tags {
        push_api_tag(&mut buckets, tag);
    }

    let parsed_page_count = u32::try_from(images.len()).ok().filter(|count| *count > 0);

    Some(NhentaiGallery {
        id: Some(gallery_id.clone()),
        title,
        cover_url,
        gallery_url: build_gallery_url(&gallery_id),
        images,
        tags: buckets.tags,
        artists: buckets.artists,
        groups: buckets.groups,
        parodies: buckets.parodies,
        characters: buckets.characters,
        languages: buckets.languages,
        categories: buckets.categories,
        pages: api.num_pages.or(parsed_page_count),
        people_ids: buckets.people_ids,
        tag_ids: buckets.tag_ids,
        people_details: buckets.people_details,
        tag_details: buckets.tag_details,
        parody_details: buckets.parody_details,
    })
}

fn push_api_tag(buckets: &mut TagBuckets, tag: ApiTag) {
    let kind = tag.kind.trim().to_ascii_lowercase();
    let name = normalize_text(&tag.name);
    if name.is_empty() {
        return;
    }

    let slug = if tag.slug.trim().is_empty() {
        slugify_identifier(&name)
    } else {
        Some(tag.slug.trim().to_ascii_lowercase())
    };
    let Some(slug) = slug else {
        return;
    };

    let relation_key = if kind == "tag" { "tags" } else { kind.as_str() };
    let relation = NhentaiRelation {
        id: format!("nhentai-{relation_key}:{slug}"),
        name: name.clone(),
    };

    match kind.as_str() {
        "tag" => {
            push_unique(&mut buckets.tags, name);
            push_unique(&mut buckets.tag_ids, relation.id.clone());
            push_unique_relation(&mut buckets.tag_details, relation);
        }
        "artist" => {
            push_unique(&mut buckets.artists, name);
            push_unique(&mut buckets.people_ids, relation.id.clone());
            push_unique_relation(&mut buckets.people_details, relation);
        }
        "group" => {
            push_unique(&mut buckets.groups, name);
            push_unique(&mut buckets.people_ids, relation.id.clone());
            push_unique_relation(&mut buckets.people_details, relation);
        }
        "parody" => {
            push_unique(&mut buckets.parodies, name);
            push_unique_relation(&mut buckets.parody_details, relation);
        }
        "character" => {
            push_unique(&mut buckets.characters, name);
            push_unique(&mut buckets.people_ids, relation.id.clone());
            push_unique_relation(&mut buckets.people_details, relation);
        }
        "language" => {
            push_unique(&mut buckets.languages, name);
            push_unique(&mut buckets.tag_ids, relation.id.clone());
            push_unique_relation(&mut buckets.tag_details, relation);
        }
        "category" => {
            push_unique(&mut buckets.categories, name);
            push_unique(&mut buckets.tag_ids, relation.id.clone());
            push_unique_relation(&mut buckets.tag_details, relation);
        }
        _ => {}
    }
}

fn api_asset_url(host: &str, path: &str) -> String {
    let path = path.trim();
    if path.is_empty() {
        String::new()
    } else if path.starts_with("https://") || path.starts_with("http://") {
        path.to_string()
    } else {
        format!(
            "{}/{}",
            host.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }
}

pub fn extract_gallery_id(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }

    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);

    let path = without_scheme
        .strip_prefix("nhentai.net/")
        .or_else(|| without_scheme.strip_prefix("www.nhentai.net/"))
        .unwrap_or(without_scheme)
        .trim_matches('/');

    let mut parts = path.split('/');

    let section = parts.next()?;
    let id = parts.next()?;

    if section == "g" && is_valid_gallery_id(id) {
        Some(id.to_string())
    } else {
        None
    }
}

#[derive(Default)]
struct TagBuckets {
    tags: Vec<String>,
    artists: Vec<String>,
    groups: Vec<String>,
    parodies: Vec<String>,
    characters: Vec<String>,
    languages: Vec<String>,
    categories: Vec<String>,
    pages: Option<u32>,
    people_ids: Vec<String>,
    tag_ids: Vec<String>,
    people_details: Vec<NhentaiRelation>,
    tag_details: Vec<NhentaiRelation>,
    parody_details: Vec<NhentaiRelation>,
}

fn parse_gallery_title(document: &Html) -> String {
    let title_selectors = ["#info h1.title", "h1.title", "meta[property=\"og:title\"]"];

    for selector_str in title_selectors {
        let selector = Selector::parse(selector_str).expect("valid title selector");
        if let Some(node) = document.select(&selector).next() {
            let value = if selector_str.starts_with("meta[") {
                node.value().attr("content").unwrap_or_default().to_string()
            } else {
                node.text().collect::<String>()
            };
            let value = value.trim_end_matches(" - nhentai");
            let cleaned = clean_title(value);
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
    }

    String::new()
}

fn parse_gallery_cover_url(document: &Html) -> String {
    let img_selector = Selector::parse("#cover img, img#cover").expect("valid cover img selector");
    if let Some(img) = document.select(&img_selector).next() {
        if let Some(src) = img
            .value()
            .attr("data-src")
            .or_else(|| img.value().attr("src"))
        {
            let normalized = normalize_url(src);
            if !normalized.is_empty() {
                return normalized;
            }
        }
    }

    let meta_selector =
        Selector::parse("meta[property=\"og:image\"]").expect("valid og:image selector");
    document
        .select(&meta_selector)
        .next()
        .and_then(|meta| meta.value().attr("content"))
        .map(normalize_url)
        .unwrap_or_default()
}

fn parse_tag_buckets(document: &Html) -> TagBuckets {
    let container_selector =
        Selector::parse("#tags .tag-container, .tag-container").expect("valid tag selector");
    let tag_selector = Selector::parse("a.tag").expect("valid tag selector");
    let tag_name_selector = Selector::parse("span.name").expect("valid tag name selector");

    let mut out = TagBuckets::default();

    for container in document.select(&container_selector) {
        let Some(label) = parse_tag_container_label(&container) else {
            continue;
        };

        let mut values = Vec::new();
        let mut relation_ids = Vec::new();
        let mut relation_details: Vec<NhentaiRelation> = Vec::new();
        let fallback_key = relation_key_for_label(&label);

        for anchor in container.select(&tag_selector) {
            let mut value = anchor
                .select(&tag_name_selector)
                .next()
                .map(|el| normalize_text(&el.text().collect::<String>()))
                .unwrap_or_default();

            if value.is_empty() {
                value = normalize_text(&anchor.text().collect::<String>());
            }

            if !value.is_empty() && !values.iter().any(|existing| existing == &value) {
                values.push(value.clone());
            }

            let href = anchor.value().attr("href").unwrap_or_default();
            let key = parse_relation_key_from_href(href)
                .or_else(|| fallback_key.map(str::to_string))
                .unwrap_or_default();
            if key.is_empty() {
                continue;
            }

            let slug = parse_relation_slug_from_href(href).or_else(|| slugify_identifier(&value));
            let Some(slug) = slug else {
                continue;
            };

            let relation_id = format!("nhentai-{key}:{slug}");
            if !relation_ids.iter().any(|existing| existing == &relation_id) {
                relation_ids.push(relation_id.clone());
            }

            let relation_name = if value.is_empty() {
                slug.replace('-', " ")
            } else {
                value.clone()
            };
            if !relation_name.is_empty() && !relation_details.iter().any(|r| r.id == relation_id) {
                relation_details.push(NhentaiRelation {
                    id: relation_id,
                    name: relation_name,
                });
            }
        }

        if values.is_empty() && relation_ids.is_empty() {
            continue;
        }

        if label == "tags" {
            push_all_unique(&mut out.tags, values);
            push_all_unique(&mut out.tag_ids, relation_ids);
            push_all_unique_relations(&mut out.tag_details, relation_details);
            continue;
        }

        if label == "artists" || label == "artist" {
            push_all_unique(&mut out.artists, values);
            push_all_unique(&mut out.people_ids, relation_ids);
            push_all_unique_relations(&mut out.people_details, relation_details);
            continue;
        }

        if label == "groups" || label == "group" {
            push_all_unique(&mut out.groups, values);
            push_all_unique(&mut out.people_ids, relation_ids);
            push_all_unique_relations(&mut out.people_details, relation_details);
            continue;
        }

        if label == "parodies" || label == "parody" {
            push_all_unique(&mut out.parodies, values);
            push_all_unique_relations(&mut out.parody_details, relation_details);
            continue;
        }

        if label == "characters" || label == "character" {
            push_all_unique(&mut out.characters, values);
            push_all_unique(&mut out.people_ids, relation_ids);
            push_all_unique_relations(&mut out.people_details, relation_details);
            continue;
        }

        if label == "languages" || label == "language" {
            push_all_unique(&mut out.languages, values);
            push_all_unique(&mut out.tag_ids, relation_ids);
            push_all_unique_relations(&mut out.tag_details, relation_details);
            continue;
        }

        if label == "categories" || label == "category" {
            push_all_unique(&mut out.categories, values);
            push_all_unique(&mut out.tag_ids, relation_ids);
            push_all_unique_relations(&mut out.tag_details, relation_details);
            continue;
        }

        if label == "pages" {
            out.pages = values.first().and_then(|value| parse_u32_from_text(value));
        }
    }

    out
}

fn relation_key_for_label(label: &str) -> Option<&'static str> {
    match label {
        "tags" | "tag" => Some("tags"),
        "artists" | "artist" => Some("artist"),
        "groups" | "group" => Some("group"),
        "parodies" | "parody" => Some("parody"),
        "characters" | "character" => Some("character"),
        "languages" | "language" => Some("language"),
        "categories" | "category" => Some("category"),
        _ => None,
    }
}

fn parse_relation_key_from_href(href: &str) -> Option<String> {
    let normalized = normalize_url(href);
    let path = normalized
        .strip_prefix("https://nhentai.net/")
        .or_else(|| normalized.strip_prefix("http://nhentai.net/"))
        .or_else(|| normalized.strip_prefix("https://www.nhentai.net/"))
        .or_else(|| normalized.strip_prefix("http://www.nhentai.net/"))
        .unwrap_or(normalized.as_str());
    let cleaned = path
        .split_once('?')
        .map(|(left, _)| left)
        .unwrap_or(path)
        .split_once('#')
        .map(|(left, _)| left)
        .unwrap_or(path);

    let mut segments = cleaned
        .trim_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty());

    let key = segments.next()?.to_ascii_lowercase();
    if key == "tag" {
        Some("tags".to_string())
    } else {
        Some(key)
    }
}

fn parse_relation_slug_from_href(href: &str) -> Option<String> {
    let normalized = normalize_url(href);
    let path = normalized
        .strip_prefix("https://nhentai.net/")
        .or_else(|| normalized.strip_prefix("http://nhentai.net/"))
        .or_else(|| normalized.strip_prefix("https://www.nhentai.net/"))
        .or_else(|| normalized.strip_prefix("http://www.nhentai.net/"))
        .unwrap_or(normalized.as_str());
    let cleaned = path
        .split_once('?')
        .map(|(left, _)| left)
        .unwrap_or(path)
        .split_once('#')
        .map(|(left, _)| left)
        .unwrap_or(path);

    cleaned
        .trim_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .next_back()
        .map(|segment| segment.to_ascii_lowercase())
}

fn slugify_identifier(value: &str) -> Option<String> {
    let mut slug = String::new();
    let mut prev_dash = false;

    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }

    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn parse_tag_container_label(container: &ElementRef<'_>) -> Option<String> {
    for child in container.children() {
        if let Some(text) = child.value().as_text() {
            let normalized = normalize_text(text)
                .trim_end_matches(':')
                .to_ascii_lowercase();
            if !normalized.is_empty() {
                return Some(normalized);
            }
        }

        let Some(element) = ElementRef::wrap(child) else {
            continue;
        };
        if element.value().name() != "span" {
            continue;
        }

        if !element
            .value()
            .classes()
            .any(|class_name| class_name == "name")
        {
            continue;
        }

        let raw = element.text().collect::<String>();
        let normalized = normalize_text(&raw)
            .trim_end_matches(':')
            .to_ascii_lowercase();
        if !normalized.is_empty() {
            return Some(normalized);
        }
    }

    None
}

fn parse_script_image_urls(document: &Html) -> Option<Vec<String>> {
    let script_selector = Selector::parse("script").expect("valid script selector");
    let media_re = Regex::new(r#"(?s)(?:\\?"media_id\\?"\s*:\s*\\?"(?P<id>\d+)\\?")"#)
        .expect("valid media regex");
    let pages_re =
        Regex::new(r#"(?s)(?:\\?"pages\\?"\s*:\s*\[(?P<pages>.*?)\])"#).expect("valid pages regex");
    let page_type_re = Regex::new(r#"(?s)(?:\\?"t\\?"\s*:\s*\\?"(?P<t>[a-z])\\?")"#)
        .expect("valid page type regex");

    for script in document.select(&script_selector) {
        let body = script.text().collect::<String>();
        if !body.contains("media_id") {
            continue;
        }

        let Some(media_caps) = media_re.captures(&body) else {
            continue;
        };
        let Some(media_id_match) = media_caps.name("id") else {
            continue;
        };
        let media_id = media_id_match.as_str();

        let Some(pages_caps) = pages_re.captures(&body) else {
            continue;
        };
        let Some(pages_blob) = pages_caps.name("pages") else {
            continue;
        };

        let page_types = page_type_re
            .captures_iter(pages_blob.as_str())
            .filter_map(|caps| caps.name("t").map(|m| m.as_str().to_string()))
            .collect::<Vec<_>>();

        if page_types.is_empty() {
            continue;
        }

        let urls = page_types
            .iter()
            .enumerate()
            .map(|(idx, page_type)| {
                format!(
                    "https://i.nhentai.net/galleries/{media_id}/{}.{}",
                    idx + 1,
                    image_extension(page_type)
                )
            })
            .collect::<Vec<_>>();

        return Some(urls);
    }

    None
}

fn parse_thumbnail_image_urls(document: &Html) -> Vec<String> {
    let thumb_selector = Selector::parse("#thumbnail-container img, .thumb-container img")
        .expect("valid thumb selector");

    let mut out = Vec::new();

    for image in document.select(&thumb_selector) {
        let Some(src) = image
            .value()
            .attr("data-src")
            .or_else(|| image.value().attr("src"))
        else {
            continue;
        };

        let normalized = normalize_url(src);
        if normalized.is_empty() {
            continue;
        }

        let full = thumbnail_to_image_url(&normalized).unwrap_or(normalized);
        if !out.iter().any(|existing| existing == &full) {
            out.push(full);
        }
    }

    out
}

fn thumbnail_to_image_url(thumbnail_url: &str) -> Option<String> {
    let thumb_re = Regex::new(
        r#"^https?://(?:t\d*|t)\.nhentai\.net/galleries/(?P<gallery>\d+)/(?P<page>\d+)t\.(?P<ext>jpg|png|gif|webp)(?:\.\w+)?$"#,
    )
    .expect("valid thumbnail regex");

    let caps = thumb_re.captures(thumbnail_url)?;
    let gallery = caps.name("gallery")?.as_str();
    let page = caps.name("page")?.as_str();
    let ext = caps.name("ext")?.as_str();

    Some(format!(
        "https://i.nhentai.net/galleries/{gallery}/{page}.{ext}"
    ))
}

fn image_extension(token: &str) -> &str {
    match token {
        "p" => "png",
        "g" => "gif",
        "w" => "webp",
        _ => "jpg",
    }
}

fn parse_u32_from_text(value: &str) -> Option<u32> {
    let digits = value
        .chars()
        .filter(|ch| ch.is_ascii_digit())
        .collect::<String>();

    if digits.is_empty() {
        None
    } else {
        digits.parse::<u32>().ok()
    }
}

fn push_all_unique(target: &mut Vec<String>, values: Vec<String>) {
    for value in values {
        if !target.iter().any(|existing| existing == &value) {
            target.push(value);
        }
    }
}

fn push_unique(target: &mut Vec<String>, value: String) {
    if !target.iter().any(|existing| existing == &value) {
        target.push(value);
    }
}

fn push_all_unique_relations(target: &mut Vec<NhentaiRelation>, values: Vec<NhentaiRelation>) {
    for value in values {
        if !target.iter().any(|existing| existing.id == value.id) {
            target.push(value);
        }
    }
}

fn push_unique_relation(target: &mut Vec<NhentaiRelation>, value: NhentaiRelation) {
    if !target.iter().any(|existing| existing.id == value.id) {
        target.push(value);
    }
}

fn deduplicate_strings(values: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();

    for value in values {
        if !out.iter().any(|existing| existing == &value) {
            out.push(value);
        }
    }

    out
}

fn is_valid_gallery_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|ch| ch.is_ascii_digit())
}

fn normalize_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_title(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut paren_depth = 0u32;
    let mut bracket_depth = 0u32;

    for ch in value.chars() {
        match ch {
            '(' => paren_depth += 1,
            ')' if paren_depth > 0 => paren_depth -= 1,
            '[' => bracket_depth += 1,
            ']' if bracket_depth > 0 => bracket_depth -= 1,
            _ if paren_depth == 0 && bracket_depth == 0 => result.push(ch),
            _ => {}
        }
    }

    normalize_text(&result)
}

fn normalize_url(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        return trimmed.to_string();
    }

    if let Some(rest) = trimmed.strip_prefix("//") {
        return format!("https://{rest}");
    }

    if trimmed.starts_with('/') {
        return format!("https://nhentai.net{trimmed}");
    }

    format!("https://nhentai.net/{trimmed}")
}

fn encode_query_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());

    for b in value.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(*b as char)
            }
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{:02X}", b)),
        }
    }

    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_search_url_does_not_add_implicit_language() {
        let url = build_search_url("soft", None, None).expect("url");
        assert_eq!(url, "https://nhentai.net/api/v2/search?query=soft");
    }

    #[test]
    fn build_search_url_respects_explicit_language() {
        assert_eq!(
            build_search_url("language:japanese tag:color", Some(2), Some("-example")).unwrap(),
            "https://nhentai.net/api/v2/search?query=language%3Ajapanese+tag%3Acolor+-example&page=2"
        );
    }

    #[test]
    fn build_search_url_appends_page() {
        let url = build_search_url("soft", Some(3), None).expect("url");
        assert_eq!(url, "https://nhentai.net/api/v2/search?query=soft&page=3");
    }

    #[test]
    fn build_search_url_page_one_omits_param() {
        let url = build_search_url("soft", Some(1), None).expect("url");
        assert_eq!(url, "https://nhentai.net/api/v2/search?query=soft");
    }

    #[test]
    fn build_search_url_appends_custom_params() {
        let url = build_search_url("soft", None, Some("-yaoi")).expect("url");
        assert_eq!(url, "https://nhentai.net/api/v2/search?query=soft+-yaoi");
    }

    #[test]
    fn build_search_url_ignores_empty_custom_params() {
        let url = build_search_url("soft", None, Some("  ")).expect("url");
        assert_eq!(url, "https://nhentai.net/api/v2/search?query=soft");
    }

    #[test]
    fn parse_lookup_gallery_id_supports_prefix_and_url() {
        assert_eq!(
            parse_lookup_gallery_id("nhentai:12345"),
            Some("12345".to_string())
        );
        assert_eq!(
            parse_lookup_gallery_id("https://nhentai.net/g/67890/"),
            Some("67890".to_string())
        );
        assert_eq!(parse_lookup_gallery_id("soft sample"), None);
    }

    #[test]
    fn parse_search_api_json_reads_title_cover_pages_and_id() {
        let json = r#"{
            "result": [
                {"id": 12345, "media_id": "111", "english_title": "[Circle] Soft Sample (Parody)",
                 "japanese_title": "Japanese Sample", "thumbnail": "galleries/111/thumb.webp",
                 "num_pages": 24, "tag_ids": [1, 2], "blacklisted": false},
                {"id": 67890, "media_id": "222", "english_title": "",
                 "japanese_title": "Another Work", "thumbnail": "galleries/222/thumb.jpg"}
            ],
            "num_pages": 3, "per_page": 25, "total": 70
        }"#;

        let page = parse_search_api_json(json, 1).expect("search page");
        assert_eq!(page.next_page, Some(2));
        assert_eq!(page.galleries.len(), 2);

        let first = &page.galleries[0];
        assert_eq!(first.id, Some("12345".to_string()));
        assert_eq!(first.title, "Soft Sample");
        assert_eq!(
            first.cover_url,
            "https://t.nhentai.net/galleries/111/thumb.webp"
        );
        assert_eq!(first.images, vec![first.cover_url.clone()]);
        assert_eq!(first.gallery_url, "https://nhentai.net/g/12345/");
        assert_eq!(first.pages, Some(24));

        assert_eq!(page.galleries[1].title, "Another Work");
        assert_eq!(page.galleries[1].pages, None);
    }

    #[test]
    fn parse_search_api_json_stops_at_the_last_page() {
        let json = r#"{"result": [{"id": 1, "english_title": "Last",
            "thumbnail": "galleries/1/thumb.jpg"}], "num_pages": 3}"#;
        assert_eq!(parse_search_api_json(json, 3).unwrap().next_page, None);

        let empty = r#"{"result": [], "num_pages": 0, "per_page": 25, "total": 0}"#;
        let page = parse_search_api_json(empty, 1).unwrap();
        assert!(page.galleries.is_empty());
        assert_eq!(page.next_page, None);
    }

    #[test]
    fn parse_search_api_json_skips_results_without_a_thumbnail() {
        let json = r#"{"result": [{"id": 1, "english_title": "No Image"},
            {"id": 2, "english_title": "Shown", "thumbnail": "galleries/2/thumb.jpg"}],
            "num_pages": 1}"#;
        let page = parse_search_api_json(json, 1).unwrap();
        assert_eq!(page.galleries.len(), 1);
        assert_eq!(page.galleries[0].id, Some("2".to_string()));

        assert!(parse_search_api_json("<html></html>", 1).is_none());
    }

    #[test]
    fn parse_gallery_html_extracts_rich_metadata_and_images() {
        let html = r#"
        <html>
          <head>
            <meta property="og:image" content="https://t.nhentai.net/galleries/555/cover.jpg" />
          </head>
          <body>
            <div id="info">
              <h1 class="title">Sample Gallery</h1>
            </div>
            <div id="tags">
              <div class="tag-container field-name">
                <span class="name">Artists:</span>
                <span class="tags"><a class="tag" href="/artist/artist-one/"><span class="name">artist-one</span></a></span>
              </div>
              <div class="tag-container field-name">
                <span class="name">Groups:</span>
                <span class="tags"><a class="tag" href="/group/group-one/"><span class="name">group-one</span></a></span>
              </div>
              <div class="tag-container field-name">
                <span class="name">Tags:</span>
                <span class="tags"><a class="tag" href="/tag/full-color/"><span class="name">full color</span></a></span>
              </div>
              <div class="tag-container field-name">
                <span class="name">Languages:</span>
                <span class="tags"><a class="tag" href="/language/english/"><span class="name">english</span></a></span>
              </div>
              <div class="tag-container field-name">
                <span class="name">Categories:</span>
                <span class="tags"><a class="tag" href="/category/doujinshi/"><span class="name">doujinshi</span></a></span>
              </div>
              <div class="tag-container field-name">
                <span class="name">Pages:</span>
                <span class="tags"><a class="tag"><span class="name">24</span></a></span>
              </div>
            </div>
            <script>
              window._gallery = {"media_id":"555","images":{"pages":[{"t":"j"},{"t":"p"}]}};
            </script>
          </body>
        </html>
        "#;

        let result = parse_gallery_html(html, "12345").expect("gallery should parse");
        assert_eq!(result.id, Some("12345".to_string()));
        assert_eq!(result.title, "Sample Gallery");
        assert_eq!(result.gallery_url, "https://nhentai.net/g/12345/");
        assert_eq!(
            result.cover_url,
            "https://t.nhentai.net/galleries/555/cover.jpg"
        );
        assert_eq!(result.artists, vec!["artist-one".to_string()]);
        assert_eq!(result.groups, vec!["group-one".to_string()]);
        assert_eq!(result.tags, vec!["full color".to_string()]);
        assert_eq!(result.languages, vec!["english".to_string()]);
        assert_eq!(result.categories, vec!["doujinshi".to_string()]);
        assert_eq!(
            result.people_ids,
            vec![
                "nhentai-artist:artist-one".to_string(),
                "nhentai-group:group-one".to_string()
            ]
        );
        assert_eq!(
            result.people_details,
            vec![
                NhentaiRelation {
                    id: "nhentai-artist:artist-one".to_string(),
                    name: "artist-one".to_string()
                },
                NhentaiRelation {
                    id: "nhentai-group:group-one".to_string(),
                    name: "group-one".to_string()
                }
            ]
        );
        assert_eq!(
            result.tag_ids,
            vec![
                "nhentai-tags:full-color".to_string(),
                "nhentai-language:english".to_string(),
                "nhentai-category:doujinshi".to_string()
            ]
        );
        assert_eq!(
            result.tag_details,
            vec![
                NhentaiRelation {
                    id: "nhentai-tags:full-color".to_string(),
                    name: "full color".to_string()
                },
                NhentaiRelation {
                    id: "nhentai-language:english".to_string(),
                    name: "english".to_string()
                },
                NhentaiRelation {
                    id: "nhentai-category:doujinshi".to_string(),
                    name: "doujinshi".to_string()
                }
            ]
        );
        assert_eq!(result.pages, Some(24));
        assert_eq!(
            result.images,
            vec![
                "https://i.nhentai.net/galleries/555/1.jpg".to_string(),
                "https://i.nhentai.net/galleries/555/2.png".to_string()
            ]
        );
    }

    #[test]
    fn parse_gallery_html_uses_thumbnail_fallback() {
        let html = r#"
        <html>
          <body>
            <h1 class="title">Fallback Gallery</h1>
            <div id="thumbnail-container">
              <img data-src="https://t5.nhentai.net/galleries/987/1t.jpg" />
            </div>
          </body>
        </html>
        "#;

        let result = parse_gallery_html(html, "987").expect("gallery should parse");
        assert_eq!(
            result.images,
            vec!["https://i.nhentai.net/galleries/987/1.jpg".to_string()]
        );
    }

    #[test]
    fn parse_gallery_html_thumbnail_fallback_handles_double_extension() {
        let html = r#"
        <html>
          <body>
            <h1 class="title">Double Ext Gallery</h1>
            <div id="thumbnail-container">
              <img data-src="https://t4.nhentai.net/galleries/123/1t.webp" />
              <img data-src="https://t4.nhentai.net/galleries/123/2t.webp.webp" />
            </div>
          </body>
        </html>
        "#;

        let result = parse_gallery_html(html, "123").expect("gallery should parse");
        assert_eq!(
            result.images,
            vec![
                "https://i.nhentai.net/galleries/123/1.webp".to_string(),
                "https://i.nhentai.net/galleries/123/2.webp".to_string(),
            ]
        );
    }

    #[test]
    fn parse_gallery_html_reads_escaped_script_json() {
        let html = r#"
        <html>
          <body>
            <h1 class="title">Escaped Script</h1>
            <script>
              window._n_app = JSON.parse("{\"media_id\":\"700\",\"images\":{\"pages\":[{\"t\":\"j\"},{\"t\":\"w\"}]}}");
            </script>
          </body>
        </html>
        "#;

        let result = parse_gallery_html(html, "700").expect("gallery should parse");
        assert_eq!(
            result.images,
            vec![
                "https://i.nhentai.net/galleries/700/1.jpg".to_string(),
                "https://i.nhentai.net/galleries/700/2.webp".to_string()
            ]
        );
    }

    #[test]
    fn parse_gallery_html_reads_artist_from_plain_text_label() {
        let html = r#"
        <html>
          <body>
            <h1 class="title">Plain Text Label</h1>
            <div id="tags">
              <div class="tag-container field-name ">
                Artists:
                <span class="tags">
                  <a href="/artist/bai-asuka/" class="tag tag-32383 ">
                    <span class="name">bai asuka</span>
                    <span class="count">574</span>
                  </a>
                </span>
              </div>
            </div>
          </body>
        </html>
        "#;

        let result = parse_gallery_html(html, "629637").expect("gallery should parse");
        assert_eq!(result.artists, vec!["bai asuka".to_string()]);
        assert_eq!(
            result.people_ids,
            vec!["nhentai-artist:bai-asuka".to_string()]
        );
        assert_eq!(
            result.people_details,
            vec![NhentaiRelation {
                id: "nhentai-artist:bai-asuka".to_string(),
                name: "bai asuka".to_string()
            }]
        );
    }

    #[test]
    fn parse_relation_search_term_group() {
        assert_eq!(
            parse_relation_search_term("nhentai-group:maiju"),
            Some("group:maiju".to_string())
        );
    }

    #[test]
    fn parse_relation_search_term_artist() {
        assert_eq!(
            parse_relation_search_term("nhentai-artist:sasaki-musashi"),
            Some("artist:sasaki-musashi".to_string())
        );
    }

    #[test]
    fn parse_relation_search_term_tags_maps_to_tag() {
        assert_eq!(
            parse_relation_search_term("nhentai-tags:full-color"),
            Some("tag:full-color".to_string())
        );
    }

    #[test]
    fn parse_relation_search_term_parody() {
        assert_eq!(
            parse_relation_search_term("nhentai-parody:naruto"),
            Some("parody:naruto".to_string())
        );
    }

    #[test]
    fn parse_relation_search_term_character() {
        assert_eq!(
            parse_relation_search_term("nhentai-character:hinata"),
            Some("character:hinata".to_string())
        );
    }

    #[test]
    fn parse_relation_search_term_language() {
        assert_eq!(
            parse_relation_search_term("nhentai-language:english"),
            Some("language:english".to_string())
        );
    }

    #[test]
    fn parse_relation_search_term_category() {
        assert_eq!(
            parse_relation_search_term("nhentai-category:doujinshi"),
            Some("category:doujinshi".to_string())
        );
    }

    #[test]
    fn parse_relation_search_term_invalid_category() {
        assert_eq!(parse_relation_search_term("nhentai-unknown:value"), None);
    }

    #[test]
    fn parse_relation_search_term_not_a_relation_id() {
        assert_eq!(parse_relation_search_term("nhentai:12345"), None);
        assert_eq!(parse_relation_search_term("some random text"), None);
        assert_eq!(parse_relation_search_term(""), None);
    }

    #[test]
    fn parse_relation_search_term_empty_slug() {
        assert_eq!(parse_relation_search_term("nhentai-artist:"), None);
        assert_eq!(parse_relation_search_term("nhentai-artist:  "), None);
    }

    #[test]
    fn parse_gallery_html_reads_parody_into_parody_details() {
        let html = r#"
        <html>
          <body>
            <h1 class="title">Parody Work</h1>
            <div id="tags">
              <div class="tag-container field-name">
                Parodies:
                <span class="tags">
                  <a href="/parody/naruto/" class="tag">
                    <span class="name">naruto</span>
                  </a>
                </span>
              </div>
            </div>
          </body>
        </html>
        "#;

        let result = parse_gallery_html(html, "282849").expect("gallery should parse");
        assert_eq!(result.parodies, vec!["naruto".to_string()]);
        assert_eq!(
            result.parody_details,
            vec![NhentaiRelation {
                id: "nhentai-parody:naruto".to_string(),
                name: "naruto".to_string()
            }]
        );
        assert!(result.tag_details.is_empty());
        assert!(result.tag_ids.is_empty());
    }

    #[test]
    fn parse_gallery_api_json_restores_all_relation_types() {
        let json = r#"
        {
          "id": 629637,
          "media_id": "3787238",
          "title": {
            "english": "[Artist] API Gallery",
            "japanese": null,
            "pretty": "API Gallery"
          },
          "cover": {
            "path": "galleries/3787238/cover.webp.webp",
            "width": 350,
            "height": 494
          },
          "num_pages": 2,
          "pages": [
            {"number": 2, "path": "galleries/3787238/2.webp"},
            {"number": 1, "path": "galleries/3787238/1.webp"}
          ],
          "tags": [
            {"id": 1, "type": "tag", "name": "full color", "slug": "full-color", "url": "/tag/full-color/", "count": 10},
            {"id": 2, "type": "artist", "name": "bai asuka", "slug": "bai-asuka", "url": "/artist/bai-asuka/", "count": 10},
            {"id": 3, "type": "group", "name": "sample group", "slug": "sample-group", "url": "/group/sample-group/", "count": 10},
            {"id": 4, "type": "character", "name": "sample character", "slug": "sample-character", "url": "/character/sample-character/", "count": 10},
            {"id": 5, "type": "parody", "name": "sample series", "slug": "sample-series", "url": "/parody/sample-series/", "count": 10},
            {"id": 6, "type": "language", "name": "english", "slug": "english", "url": "/language/english/", "count": 10},
            {"id": 7, "type": "category", "name": "manga", "slug": "manga", "url": "/category/manga/", "count": 10}
          ]
        }
        "#;

        let result = parse_gallery_api_json(json).expect("gallery API should parse");

        assert_eq!(result.id.as_deref(), Some("629637"));
        assert_eq!(result.title, "API Gallery");
        assert_eq!(result.pages, Some(2));
        assert_eq!(
            result.cover_url,
            "https://t.nhentai.net/galleries/3787238/cover.webp.webp"
        );
        assert_eq!(
            result.images,
            vec![
                "https://i.nhentai.net/galleries/3787238/1.webp".to_string(),
                "https://i.nhentai.net/galleries/3787238/2.webp".to_string()
            ]
        );
        assert_eq!(result.tags, vec!["full color"]);
        assert_eq!(result.artists, vec!["bai asuka"]);
        assert_eq!(result.groups, vec!["sample group"]);
        assert_eq!(result.characters, vec!["sample character"]);
        assert_eq!(result.parodies, vec!["sample series"]);
        assert_eq!(result.languages, vec!["english"]);
        assert_eq!(result.categories, vec!["manga"]);
        assert_eq!(
            result.people_ids,
            vec![
                "nhentai-artist:bai-asuka",
                "nhentai-group:sample-group",
                "nhentai-character:sample-character"
            ]
        );
        assert_eq!(
            result.tag_ids,
            vec![
                "nhentai-tags:full-color",
                "nhentai-language:english",
                "nhentai-category:manga"
            ]
        );
        assert_eq!(result.people_details.len(), 3);
        assert_eq!(result.tag_details.len(), 3);
        assert_eq!(
            result.parody_details,
            vec![NhentaiRelation {
                id: "nhentai-parody:sample-series".to_string(),
                name: "sample series".to_string()
            }]
        );
    }

    #[test]
    fn parse_gallery_api_json_rejects_invalid_json() {
        assert!(parse_gallery_api_json("not json").is_none());
    }
}
