use super::*;

#[test]
fn base64_body_edits_keep_local_completions_and_cross_file_navigation_current() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/base64");
    let main = root.join("src/main.rils");
    let codec = root.join("src/codec.rils");
    let entry = fs::read_to_string(&main).unwrap();
    let library = fs::read_to_string(&codec).unwrap();
    let mut client = Client::start(json!({"capabilities": {}, "rootUri": uri(&root)}), None);
    open(&mut client, &main, &entry);
    open(&mut client, &codec, &library);
    let renamed = entry.replace("data_url", "attachment_codec");
    change(&mut client, &main, &renamed, 2);
    let hover = client.request(
        "textDocument/hover",
        at(&main, &renamed, "attachment_codec =", 1),
    );
    assert!(
        hover["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("attachment_codec: codec::Base64"),
        "{hover}"
    );
    let candidates = client.request(
        "textDocument/completion",
        at(&main, &renamed, "&attachment_codec", "&attachment_".len()),
    );
    assert!(
        candidates["result"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "attachment_codec"),
        "{candidates}"
    );
    assert_eq!(diagnostics(&client, &main), json!([]));

    let shifted = library.replace("pub fn standard()", "\n\npub fn standard()");
    change(&mut client, &codec, &shifted, 2);
    let target = client.request(
        "textDocument/definition",
        at(&main, &renamed, "standard()", 2),
    );
    assert_eq!(target["result"]["uri"], uri(&codec));
    assert_eq!(
        target["result"]["range"]["start"],
        at(&codec, &shifted, "fn standard()", 3)["position"]
    );
    assert_eq!(diagnostics(&client, &main), json!([]));

    let signature = shifted.replace("fn standard()", "fn standard(flag: bool)");
    change(&mut client, &codec, &signature, 3);
    let help = client.request(
        "textDocument/signatureHelp",
        at(&main, &renamed, "standard()", "standard(".len()),
    );
    assert!(
        help["result"]["signatures"][0]["label"]
            .as_str()
            .unwrap()
            .contains("bool"),
        "{help}"
    );
    assert!(!diagnostics(&client, &main).as_array().unwrap().is_empty());
    change(
        &mut client,
        &main,
        &renamed.replace("standard()", "standard(true)"),
        3,
    );
    assert_eq!(client.wait_for_diagnostics(&uri(&main), 3), json!([]));
    client.shutdown();
}
