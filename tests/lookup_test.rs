use std::collections::HashMap;

use extism::*;
use rs_plugin_common_interfaces::{
    domain::{book::BookType, person::PersonType, rs_ids::RsIds},
    lookup::{
        RsLookupBook, RsLookupMetadataResult, RsLookupMetadataResults, RsLookupQuery,
        RsLookupSourceResult, RsLookupWrapper,
    },
    CustomParamTypes,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PaginatedLookupSourceResult {
    result: RsLookupSourceResult,
    next_page_key: Option<String>,
}

fn build_plugin() -> Plugin {
    let wasm = Wasm::file("target/wasm32-unknown-unknown/release/rs_plugin_nh.wasm");
    let manifest = Manifest::new([wasm]).with_allowed_host("nhentai.net");
    Plugin::new(&manifest, [], true).expect("Failed to create plugin")
}

fn call_lookup_source(plugin: &mut Plugin, input: &RsLookupWrapper) -> PaginatedLookupSourceResult {
    let input_str = serde_json::to_string(input).unwrap();
    let output = plugin
        .call::<&str, &[u8]>("lookup", &input_str)
        .expect("lookup call failed");
    serde_json::from_slice(output).expect("Failed to parse paginated lookup source result")
}

fn call_lookup(plugin: &mut Plugin, input: &RsLookupWrapper) -> RsLookupMetadataResults {
    let input_str = serde_json::to_string(input).unwrap();
    let output = plugin
        .call::<&str, &[u8]>("lookup_metadata", &input_str)
        .expect("lookup_metadata call failed");
    serde_json::from_slice(output).expect("Failed to parse lookup output")
}

#[test]
fn test_infos_reports_the_crate_version() {
    let mut plugin = build_plugin();
    let output = plugin
        .call::<&str, &[u8]>("infos", "")
        .expect("infos call failed");
    let infos: serde_json::Value = serde_json::from_slice(output).expect("infos json");
    let minor: u64 = env!("CARGO_PKG_VERSION_MINOR").parse().unwrap();
    assert_eq!(infos["version"], minor, "0.N.0 is version N");
}

#[test]
fn test_lookup_empty_name_returns_404() {
    let mut plugin = build_plugin();

    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some(String::new()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let input_str = serde_json::to_string(&input).unwrap();
    let error = plugin
        .call::<&str, &[u8]>("lookup_metadata", &input_str)
        .expect_err("Expected 404 error for empty search");

    let message = error.to_string();
    assert!(
        message.contains("Not supported") || message.contains("404"),
        "Expected error message to mention 404/Not supported, got: {message}"
    );
}

#[test]
fn test_lookup_exhibitionism_live_when_enabled() {
    let mut plugin = build_plugin();

    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let results = call_lookup(&mut plugin, &input);
    assert!(
        !results.results.is_empty(),
        "Expected at least one result for 'cheating'"
    );

    let first = &results.results[0];
    let book = match &first.metadata {
        RsLookupMetadataResult::Book(book) => book,
        _ => panic!("Expected book metadata"),
    };
    assert!(
        !book.name.trim().is_empty(),
        "Expected a non-empty book name in the first result"
    );

    assert!(
        first
            .relations
            .as_ref()
            .and_then(|relations| relations.ext_images.as_ref())
            .map(|arr| !arr.is_empty())
            .unwrap_or(false),
        "Expected at least one image in the first result"
    );
}

#[test]
fn test_lookup_direct_id_629637_live_when_enabled() {
    let mut plugin = build_plugin();

    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("nhentai:629637".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let results = call_lookup(&mut plugin, &input);
    assert!(
        !results.results.is_empty(),
        "Expected at least one result for direct id nhentai:629637"
    );

    let first = &results.results[0];
    let book = match &first.metadata {
        RsLookupMetadataResult::Book(book) => book,
        _ => panic!("Expected book metadata"),
    };

    assert_eq!(
        Some(book.id.as_str()),
        Some("nhentai:629637"),
        "Expected direct-id lookup to preserve nhentai id"
    );

    assert_eq!(
        book.params
            .as_ref()
            .and_then(|v| v.get("nhentaiId"))
            .and_then(|v| v.as_str()),
        Some("629637"),
        "Expected params.nhentaiId to match the requested id"
    );

    assert_eq!(
        book.params
            .as_ref()
            .and_then(|v| v.get("nhentaiUrl"))
            .and_then(|v| v.as_str()),
        Some("https://nhentai.net/g/629637/"),
        "Expected params.nhentaiUrl to point to the direct gallery URL"
    );

    assert!(
        book.params
            .as_ref()
            .and_then(|v| v.get("artists"))
            .and_then(|v| v.as_array())
            .map(|arr| !arr.is_empty())
            .unwrap_or(false),
        "Expected at least one artist extracted from the gallery page"
    );

    let relations = first.relations.as_ref().expect("Expected relations");
    assert!(
        relations
            .people_details
            .as_ref()
            .map(|people| !people.is_empty())
            .unwrap_or(false),
        "Expected artist/group author credits and separate characters"
    );
    assert!(
        relations
            .people_details
            .as_ref()
            .map(|people| people.iter().all(|credit| {
                let expected = if credit.person.id.starts_with("nhentai-character:") {
                    PersonType::Character
                } else {
                    PersonType::Author
                };
                credit.person.kind.is_some() && credit.roles == Some(vec![expected])
            }))
            .unwrap_or(false),
        "Expected every people relation to include its type"
    );
    assert!(
        relations
            .tags_details
            .as_ref()
            .map(|tags| !tags.is_empty())
            .unwrap_or(false),
        "Expected tag/language/category relations"
    );
    assert!(
        relations
            .tags_details
            .as_ref()
            .map(|tags| tags.iter().all(|tag| tag.kind.is_some()))
            .unwrap_or(false),
        "Expected every tag relation to include its type"
    );

    assert!(
        first
            .relations
            .as_ref()
            .and_then(|relations| relations.ext_images.as_ref())
            .map(|arr| !arr.is_empty())
            .unwrap_or(false),
        "Expected at least one image in direct-id lookup result"
    );
    /*
    println!(
        "Direct ID lookup result: tags {:?}",
        first
            .relations
            .as_ref()
            .and_then(|relations| relations.tags_details.as_ref())
    );
    println!(
        "Direct ID lookup result: people {:?}",
        first
            .relations
            .as_ref()
            .and_then(|relations| relations.people_details.as_ref())
    );*/
}

#[test]
fn test_lookup_direct_id_282849_returns_series_relation() {
    let mut plugin = build_plugin();

    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("nhentai:282849".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let results = call_lookup(&mut plugin, &input);
    let first = results.results.first().expect("Expected a gallery result");
    let series = first
        .relations
        .as_ref()
        .and_then(|relations| relations.series_details.as_ref())
        .expect("Expected series relations");

    assert!(
        series.iter().any(|serie| {
            serie.id == "nhentai-parody:air-gear" && serie.name.eq_ignore_ascii_case("air gear")
        }),
        "Expected the air gear parody as a series relation"
    );

    let RsLookupMetadataResult::Book(book) = &first.metadata else {
        panic!("Expected book metadata");
    };
    assert_eq!(
        book.kind,
        Some(BookType::Doujinshi),
        "typed by its category"
    );
}

#[test]
fn test_lookup_direct_id_624988_parodies_returned() {
    let mut plugin = build_plugin();

    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("nhentai:624988".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let results = call_lookup(&mut plugin, &input);
    assert!(
        !results.results.is_empty(),
        "Expected at least one result for direct id nhentai:624988"
    );

    let first = &results.results[0];
    let book = match &first.metadata {
        RsLookupMetadataResult::Book(book) => book,
        _ => panic!("Expected book metadata"),
    };

    assert_eq!(
        Some(book.id.as_str()),
        Some("nhentai:624988"),
        "Expected direct-id lookup to preserve nhentai id"
    );

    assert!(
        book.params
            .as_ref()
            .and_then(|v| v.get("parodies"))
            .and_then(|v| v.as_array())
            .map(|arr| !arr.is_empty())
            .unwrap_or(false),
        "Expected at least one parody extracted from the gallery page"
    );

    println!(
        "Direct ID lookup result: tags {:?}",
        first
            .relations
            .as_ref()
            .and_then(|relations| relations.series.as_ref())
    );
}

#[test]
fn test_lookup_571095_returns_group_download() {
    let mut plugin = build_plugin();

    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("test".to_string()),
            ids: Some(RsIds::try_from(vec!["nhentai:571095".to_string()]).unwrap()),
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let input_str = serde_json::to_string(&input).unwrap();
    let output = plugin
        .call::<&str, &[u8]>("lookup", &input_str)
        .expect("lookup call failed");
    let result: PaginatedLookupSourceResult =
        serde_json::from_slice(output).expect("Failed to parse lookup output");

    match result.result {
        RsLookupSourceResult::GroupRequest(groups) => {
            assert!(!groups.is_empty(), "Expected at least one group");
            let group = &groups[0];
            assert!(group.group, "Expected group flag to be true");
            assert!(
                !group.requests.is_empty(),
                "Expected multiple image requests in group"
            );
            let infos = group.infos.as_ref().expect("Expected relation metadata");
            assert!(
                infos
                    .add_people
                    .as_ref()
                    .map(|people| !people.is_empty())
                    .unwrap_or(false),
                "Expected people relations in the group download"
            );
            assert!(
                infos
                    .add_tags
                    .as_ref()
                    .map(|tags| !tags.is_empty())
                    .unwrap_or(false),
                "Expected tag relations in the group download"
            );
        }
        other => panic!("Expected GroupRequest, got {:?}", other),
    }
}

#[test]
fn test_lookup_metadata_falls_back_to_name_search_on_unknown_id() {
    let mut plugin = build_plugin();

    // nhentai:999999999 should not exist; the name "cheating" should produce search results.
    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: Some(RsIds::try_from(vec!["nhentai:999999999".to_string()]).unwrap()),
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let results = call_lookup(&mut plugin, &input);
    assert!(
        !results.results.is_empty(),
        "Expected search fallback to return results when direct ID is unknown"
    );
    let book = match &results.results[0].metadata {
        RsLookupMetadataResult::Book(book) => book,
        _ => panic!("Expected book metadata"),
    };
    assert!(
        !book.name.trim().is_empty(),
        "Expected a non-empty book name from fallback search"
    );
}

#[test]
fn test_lookup_returns_group_for_name_only_search() {
    let mut plugin = build_plugin();

    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let result = call_lookup_source(&mut plugin, &input);
    let RsLookupSourceResult::GroupRequest(groups) = result.result else {
        panic!("Expected GroupRequest for name-only search");
    };
    assert!(
        !groups.is_empty(),
        "Expected at least one group from name search"
    );
    assert!(
        groups.iter().all(|g| g.group),
        "Expected all results to have group flag set"
    );
    println!("Name-only search returned {} groups", groups.len());
}

#[test]
fn test_lookup_falls_back_to_name_search_on_unknown_id() {
    let mut plugin = build_plugin();

    // nhentai:999999999 should not exist; the name "cheating" should produce search results.
    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: Some(RsIds::try_from(vec!["nhentai:999999999".to_string()]).unwrap()),
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let result = call_lookup_source(&mut plugin, &input);
    let RsLookupSourceResult::GroupRequest(groups) = result.result else {
        panic!("Expected GroupRequest from name fallback after unknown ID");
    };
    assert!(
        !groups.is_empty(),
        "Expected search fallback to produce groups"
    );
    println!(
        "Fallback search returned {} groups, first has {} requests",
        groups.len(),
        groups[0].requests.len()
    );
}

#[test]
fn test_lookup_metadata_search_returns_next_page_key() {
    let mut plugin = build_plugin();

    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let results = call_lookup(&mut plugin, &input);
    assert!(
        !results.results.is_empty(),
        "Expected at least one result for 'cheating'"
    );
    assert_eq!(
        results.next_page_key,
        Some("2".to_string()),
        "Expected next_page_key to be '2' for the first page of search results"
    );
    println!(
        "Search returned {} results, next_page_key: {:?}",
        results.results.len(),
        results.next_page_key
    );
}

#[test]
fn test_lookup_source_search_returns_next_page_key() {
    let mut plugin = build_plugin();

    let first_page_input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let first_page = call_lookup_source(&mut plugin, &first_page_input);
    let RsLookupSourceResult::GroupRequest(first_page_groups) = first_page.result else {
        panic!("Expected grouped downloads on the first page");
    };
    let first_page_url = first_page_groups[0].requests[0].url.clone();
    let next_page_key = first_page
        .next_page_key
        .expect("Expected a continuation cursor");
    assert_eq!(next_page_key, "2");

    let second_page_input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: None,
            page_key: Some(next_page_key),
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let second_page = call_lookup_source(&mut plugin, &second_page_input);
    let RsLookupSourceResult::GroupRequest(second_page_groups) = second_page.result else {
        panic!("Expected grouped downloads on the second page");
    };
    assert_ne!(first_page_url, second_page_groups[0].requests[0].url);
}

#[test]
fn test_lookup_metadata_relation_id_artist_search() {
    let mut plugin = build_plugin();

    let input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("nhentai-artist:bai-asuka".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let results = call_lookup(&mut plugin, &input);
    assert!(
        !results.results.is_empty(),
        "Expected at least one result for artist relation ID 'nhentai-artist:bai-asuka'"
    );

    let first = &results.results[0];
    let book = match &first.metadata {
        RsLookupMetadataResult::Book(book) => book,
        _ => panic!("Expected book metadata"),
    };
    assert!(
        !book.name.trim().is_empty(),
        "Expected a non-empty book name from artist relation ID search"
    );
    println!(
        "Relation ID artist search returned {} results, first: {}",
        results.results.len(),
        book.name
    );
}

#[test]
fn test_lookup_metadata_page_2_returns_different_results() {
    let mut plugin = build_plugin();

    let page1_input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let page1 = call_lookup(&mut plugin, &page1_input);
    assert!(!page1.results.is_empty(), "Expected page 1 results");

    let page2_input = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: None,
            page_key: Some("2".to_string()),
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let page2 = call_lookup(&mut plugin, &page2_input);
    assert!(!page2.results.is_empty(), "Expected page 2 results");

    // Extract first result IDs from each page to confirm they differ
    let page1_first_id = match &page1.results[0].metadata {
        RsLookupMetadataResult::Book(book) => book.id.clone(),
        _ => panic!("Expected book metadata on page 1"),
    };
    let page2_first_id = match &page2.results[0].metadata {
        RsLookupMetadataResult::Book(book) => book.id.clone(),
        _ => panic!("Expected book metadata on page 2"),
    };

    assert_ne!(
        page1_first_id, page2_first_id,
        "Expected page 1 and page 2 to return different results"
    );
    println!(
        "Page 1 first: {}, Page 2 first: {}, Page 2 next_page_key: {:?}",
        page1_first_id, page2_first_id, page2.next_page_key
    );
}

#[test]
fn test_lookup_metadata_with_custom_search_params() {
    let mut plugin = build_plugin();

    // Search without custom params
    let input_without = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: None,
    };

    let results_without = call_lookup(&mut plugin, &input_without);
    assert!(
        !results_without.results.is_empty(),
        "Expected results without custom params"
    );

    // Search with custom params that narrow results
    let mut params = HashMap::new();
    params.insert(
        "custom_search_params".to_string(),
        CustomParamTypes::Text(Some("-netorare".to_string())),
    );

    let input_with = RsLookupWrapper {
        query: RsLookupQuery::Book(RsLookupBook {
            author: None,
            name: Some("cheating".to_string()),
            ids: None,
            page_key: None,
            ..Default::default()
        }),
        credential: None,
        params: Some(params),
    };

    let results_with = call_lookup(&mut plugin, &input_with);
    assert!(
        !results_with.results.is_empty(),
        "Expected results with custom params"
    );

    // The results should differ since we excluded a tag
    let id_without = match &results_without.results[0].metadata {
        RsLookupMetadataResult::Book(book) => book.id.clone(),
        _ => panic!("Expected book metadata"),
    };
    let id_with = match &results_with.results[0].metadata {
        RsLookupMetadataResult::Book(book) => book.id.clone(),
        _ => panic!("Expected book metadata"),
    };

    println!(
        "Without custom params first: {}, With custom params first: {}",
        id_without, id_with
    );
}

#[test]
fn test_structured_unsupported_filter_is_not_silently_dropped() {
    let mut plugin = build_plugin();
    let input = serde_json::json!({
        "query": {"book": {
            "name": "sample title",
            "people": [{"name": "someone", "role": "Director"}],
            "tags": [{"name": "full color"}]
        }}
    })
    .to_string();
    let output = plugin.call::<&str, &[u8]>("lookup", &input).unwrap();
    let result: PaginatedLookupSourceResult = serde_json::from_slice(output).unwrap();
    assert!(matches!(result.result, RsLookupSourceResult::NotApplicable));
    for export in ["lookup_metadata", "lookup_metadata_images"] {
        let error = plugin.call::<&str, &[u8]>(export, &input).unwrap_err();
        assert!(error.to_string().contains("Not supported"));
    }
}

#[test]
fn test_structured_people_filter_without_title_across_exports() {
    let mut plugin = build_plugin();
    let input: RsLookupWrapper = serde_json::from_value(serde_json::json!({
        "query": {"book": {
            "people": [{"ids":{"nhentai-artist":"bai-asuka"}, "role":"Author"}]
        }}
    }))
    .unwrap();
    assert!(!call_lookup(&mut plugin, &input).results.is_empty());
    assert!(matches!(call_lookup_source(&mut plugin, &input).result,
        RsLookupSourceResult::GroupRequest(groups) if !groups.is_empty()));
    let wire = serde_json::to_string(&input).unwrap();
    let output = plugin
        .call::<&str, &[u8]>("lookup_metadata_images", &wire)
        .unwrap();
    let images: Vec<serde_json::Value> = serde_json::from_slice(output).unwrap();
    assert!(!images.is_empty());
}

#[test]
fn test_structured_tag_filter_without_title() {
    let mut plugin = build_plugin();
    let input: RsLookupWrapper = serde_json::from_value(serde_json::json!({
        "query": {"book": {
            "tags": [{"name": "cheating"}]
        }}
    }))
    .unwrap();

    let results = call_lookup(&mut plugin, &input);
    assert!(
        !results.results.is_empty(),
        "Expected results for structured tag filter 'cheating'"
    );
}

#[test]
fn test_structured_tag_filter_with_english_language_param() {
    let mut plugin = build_plugin();
    let mut params = HashMap::new();
    params.insert(
        "custom_search_params".to_string(),
        CustomParamTypes::Text(Some("language:english".to_string())),
    );
    let input: RsLookupWrapper = serde_json::from_value(serde_json::json!({
        "query": {"book": {
            "tags": [{"name": "cheating"}]
        }},
        "params": params
    }))
    .unwrap();

    let results = call_lookup(&mut plugin, &input);
    assert!(
        !results.results.is_empty(),
        "Expected English results for structured tag filter 'cheating'"
    );
}

#[test]
fn test_structured_cheating_tag_with_user_exclusions() {
    let mut plugin = build_plugin();
    let mut params = HashMap::new();
    params.insert(
        "custom_search_params".to_string(),
        CustomParamTypes::Text(Some(
            "-yaoi -lolicon -tag:\"gender-bender\" -shemale".to_string(),
        )),
    );
    let input: RsLookupWrapper = serde_json::from_value(serde_json::json!({
        "query": {"book": {
            "name": null,
            "ids": null,
            "tags": [{"name": "cheating"}]
        }},
        "credential": null,
        "params": params
    }))
    .unwrap();

    let results = call_lookup(&mut plugin, &input);
    assert!(
        !results.results.is_empty(),
        "Expected results for cheating with user exclusions"
    );
}
