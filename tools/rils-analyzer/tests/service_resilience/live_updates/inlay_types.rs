use super::*;

#[test]
fn later_uses_fill_the_binding_hint_and_written_types_open_the_same_declaration() {
    let path = fixture("live_updates/inlay_sets.rils");
    let text = fs::read_to_string(&path).unwrap();
    let mut client = Client::start(
        json!({"capabilities": {}, "initializationOptions": {"builtinDocuments": true}}),
        None,
    );
    open(&mut client, &path, &text);
    let params = json!({"textDocument": {"uri": uri(&path)}});
    let reply = client.request("textDocument/inlayHint", params.clone());
    let hints = reply["result"].as_array().unwrap();
    assert!(
        diagnostics(&client, &path)
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["severity"] != 1)
    );
    let set = hint_at(hints, &path, &text, "let mut set");
    let explicit = hint_at(hints, &path, &text, "let explicit");
    assert_eq!(set["label"], explicit["label"]);
    let parts = set["label"].as_array().unwrap();
    assert_eq!(
        parts
            .iter()
            .map(|p| p["value"].as_str().unwrap())
            .collect::<String>(),
        ": HashSet<i32>"
    );
    for (needle, advance, index) in [
        ("HashSet::new()", 0, 1),
        ("HashSet::<i32>", 0, 1),
        ("HashSet::<i32>", "HashSet::<".len(), 3),
        ("annotated: HashSet", "annotated: ".len(), 1),
        ("HashSet<i32>", "HashSet<".len(), 3),
        ("Keys::new()", 0, 1),
        ("HashSet as Keys", 0, 1),
        ("api::Tags::<", "api::".len(), 1),
    ] {
        let location = client.request("textDocument/definition", at(&path, &text, needle, advance));
        assert_eq!(
            location["result"], parts[index]["location"],
            "{needle} + {advance}: {location}"
        );
    }
    let local = client.request(
        "textDocument/definition",
        at(
            &path,
            &text,
            "other: local::HashSet",
            "other: local::".len(),
        ),
    );
    assert_eq!(local["result"]["uri"], uri(&path));
    assert_eq!(
        local["result"]["range"]["start"],
        at(&path, &text, "struct HashSet", 7)["position"]
    );
    let incomplete = text.replace("set.insert(9);", "");
    change(&mut client, &path, &incomplete, 2);
    let reply = client.request("textDocument/inlayHint", params.clone());
    let position = at(&path, &incomplete, "let mut set", "let mut set".len());
    assert!(
        reply["result"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hint| hint["position"] != position["position"])
    );
    assert!(
        diagnostics(&client, &path)
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["message"].as_str().unwrap().contains("cannot infer"))
    );
    let changed = text.replace("insert(9)", "insert(9u8)");
    change(&mut client, &path, &changed, 3);
    let reply = client.request("textDocument/inlayHint", params);
    let hint = hint_at(
        reply["result"].as_array().unwrap(),
        &path,
        &changed,
        "let mut set",
    );
    assert_eq!(hint["label"][3]["value"], "u8");
    client.shutdown();
}

fn hint_at<'a>(hints: &'a [Value], path: &Path, text: &str, binding: &str) -> &'a Value {
    let position = at(path, text, binding, binding.len())["position"].clone();
    hints
        .iter()
        .find(|hint| hint["position"] == position)
        .unwrap_or_else(|| panic!("missing {binding}: {hints:?}"))
}

#[test]
fn inferred_names_link_to_their_own_declarations_and_builtin_documents() {
    let path = fixture("live_updates/inlay_types.rils");
    let original = fs::read_to_string(&path).unwrap();
    let mut client = Client::start(
        json!({"capabilities": {}, "initializationOptions": {"builtinDocuments": true}}),
        None,
    );
    open(&mut client, &path, &original);
    let params = json!({"textDocument":{"uri":uri(&path)}});
    // An unsaved edit moves a declaration and its documentation.
    for (version, text) in [
        original.clone(),
        original.replace("mod right {", "\n\nmod right {"),
    ]
    .iter()
    .enumerate()
    {
        if version > 0 {
            change(&mut client, &path, text, 2);
        }
        let reply = client.request("textDocument/inlayHint", params.clone());
        let hints = reply["result"].as_array().unwrap();
        let pair = hint_at(hints, &path, text, "let pair");
        assert!(pair.get("tooltip").is_none());
        let parts = pair["label"].as_array().unwrap();
        let readings: Vec<_> = parts
            .iter()
            .filter(|part| part["value"] == "Reading")
            .collect();
        assert_eq!(readings.len(), 2, "{pair}");
        for (part, doc) in readings.into_iter().zip(["indoor", "outdoor"]) {
            let target = &part["location"];
            let request = json!({"textDocument": {"uri": target["uri"]}, "position": target["range"]["start"]});
            assert_eq!(
                client.request("textDocument/definition", request.clone())["result"],
                *target
            );
            assert!(part.get("tooltip").is_none());
            let hover = client.request("textDocument/hover", request);
            let tooltip = hover["result"]["contents"]["value"].as_str().unwrap();
            assert!(
                tooltip.contains("pub struct Reading") && tooltip.contains(doc),
                "{tooltip}"
            );
            assert_eq!(part["location"]["uri"], uri(&path));
            let start = text.find(doc).unwrap();
            let name = start + text[start..].find("struct Reading").unwrap() + "struct ".len();
            assert_eq!(
                part["location"]["range"]["start"],
                at(&path, text, &text[..name], name)["position"]
            );
        }
        assert!(
            parts
                .iter()
                .filter(|p| p["value"] != "Reading")
                .all(|p| p.get("location").is_none() && p.get("tooltip").is_none())
        );
        let generic = hint_at(hints, &path, text, "let result");
        assert_eq!(
            generic["label"][1]["location"]["range"]["start"],
            at(&path, text, "identity<T>", 9)["position"],
            "{generic}"
        );
        let nested = hint_at(hints, &path, text, "let nested");
        let number = hint_at(hints, &path, text, "let number");
        for (hint, name, ext) in [
            (nested, "Vec", "rils"),
            (nested, "Option", "rils"),
            (number, "i32", "md"),
        ] {
            let part = hint["label"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["value"] == name)
                .unwrap();
            let path = format!("/{name}.{ext}");
            assert_eq!(
                part["location"]["uri"],
                format!("rils-stdlib:{path}"),
                "{part}"
            );
            assert!(part["tooltip"]["value"].as_str().unwrap().contains(name));
            let page = client.request("rils/builtinDocument", json!({"path": path}));
            let range = &part["location"]["range"];
            assert_eq!(page["result"]["selection"], *range);
            let line = page["result"]["text"]
                .as_str()
                .unwrap()
                .lines()
                .nth(range["start"]["line"].as_u64().unwrap() as usize)
                .unwrap();
            let columns = |end: &str| range[end]["character"].as_u64().unwrap() as usize;
            let selected: Vec<_> = line
                .encode_utf16()
                .skip(columns("start"))
                .take(columns("end") - columns("start"))
                .collect();
            assert_eq!(String::from_utf16(&selected).unwrap(), name);
        }
        let annotated = at(&path, text, "let annotated", "let annotated".len());
        assert!(
            hints
                .iter()
                .all(|hint| hint["position"] != annotated["position"])
        );
    }
    client.shutdown();
}
