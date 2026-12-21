//! Specification tests for `orfevre` (`carte`, `hotesse`, `cuisinier`, `exotique`, `emporter`).

use std::collections::BTreeMap;
use std::io::{Cursor, Write};

use apporter::{convert_ccfolia_character, convert_ccfolia_room_zip};
use carte::{
    BINDING_CHARACTER_PROFILE, BINDING_CHARACTER_SECRET, BINDING_CHARACTER_STATUS,
    BINDING_LOBBY_LOG_PREFIX, BINDING_LOBBY_ROOMDATA, BINDING_SCENE_LOG_PREFIX,
    BINDING_SCENE_TABLETOP, GenerastNode, ManifestId, SCHEME_CHARACTER, SCHEME_SCENE, UserId,
    flatten_toml_leaves, unflatten_toml_leaves,
};
use orfevre::cuisinier::{from_json, render_html, to_json};
use orfevre::emporter::{
    build_default_room_zip, inspect_room_zip_accounts, remap_room_zip_accounts,
};
use orfevre::hotesse::{MetroGraph, SceneInput, build_metro_graph};
use zip::write::SimpleFileOptions;

fn uid(b: u8) -> UserId {
    UserId::from_raw([b; 16])
}

#[test]
fn carte_binding_constants_and_generast_json_schema() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / carte
    assert_eq!(BINDING_SCENE_TABLETOP, "argenterie.scene.tabletop");
    assert_eq!(BINDING_SCENE_LOG_PREFIX, "argenterie.scene.log.");
    assert_eq!(BINDING_LOBBY_ROOMDATA, "argenterie.lobby.roomdata");
    assert_eq!(BINDING_LOBBY_LOG_PREFIX, "argenterie.lobby.log.");
    assert_eq!(BINDING_CHARACTER_PROFILE, "argenterie.character.profile");
    assert_eq!(BINDING_CHARACTER_STATUS, "argenterie.character.status");
    assert_eq!(BINDING_CHARACTER_SECRET, "argenterie.character.secret");
    assert_eq!(SCHEME_SCENE, "argenterie.scene");
    assert_eq!(SCHEME_CHARACTER, "argenterie.character");

    let all_variants = vec![
        GenerastNode::text("plain"),
        GenerastNode::bold(vec![GenerastNode::text("b")]),
        GenerastNode::italic(vec![GenerastNode::text("i")]),
        GenerastNode::size(1.5, vec![GenerastNode::text("big")]),
        GenerastNode::text_color(0xff0000ff, vec![GenerastNode::text("red")]),
        GenerastNode::ruby("かな", vec![GenerastNode::text("仮名")]),
        GenerastNode::boten(vec![GenerastNode::text("強調")]),
        GenerastNode::bosen(vec![GenerastNode::text("下線")]),
        GenerastNode::indent(2, vec![GenerastNode::text("ind")]),
        GenerastNode::low_flying(1, vec![GenerastNode::text("low")]),
        GenerastNode::wrap(20, vec![GenerastNode::text("wrap")]),
        GenerastNode::pill(0x00ff00ff, vec![GenerastNode::text("pill")]),
        GenerastNode::freeze(vec![GenerastNode::text("frozen")]),
    ];

    for node in &all_variants {
        let json = to_json(node).unwrap();
        let val: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(val.get("type").is_some(), "missing type tag in {json}");
        let round = from_json(&json).unwrap();
        assert_eq!(round, *node);
    }

    let text_json = to_json(&GenerastNode::text("hello")).unwrap();
    assert_eq!(text_json, r#"{"type":"Text","text":"hello"}"#);
}

#[test]
fn carte_flatten_and_unflatten_toml_roundtrip() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / carte leaf-key TOML conversion
    let input = r#"
[argenterie.character]
name = "Alice"
hp = 12
active = true
tags = ["investigator", "coC7"]

[argenterie.character."dot.key"]
score = 3.5

[argenterie.empty]
"#;

    let leaves = flatten_toml_leaves(input).unwrap();
    assert_eq!(
        leaves.get("argenterie.character.name").unwrap(),
        "\"Alice\""
    );
    assert_eq!(leaves.get("argenterie.character.hp").unwrap(), "12");
    assert_eq!(leaves.get("argenterie.character.active").unwrap(), "true");
    assert!(leaves.contains_key("argenterie.character.\"dot.key\".score"));
    assert_eq!(leaves.get("argenterie.empty").unwrap(), "{}");

    let reconstructed = unflatten_toml_leaves(&leaves).unwrap();
    let orig_val: toml::Value = toml::from_str(input).unwrap();
    let round_val: toml::Value = toml::from_str(&reconstructed).unwrap();
    assert_eq!(orig_val, round_val);

    // Conflicting scalar vs table key must fail cleanly.
    let mut bad = BTreeMap::new();
    bad.insert("a".to_string(), "1".to_string());
    bad.insert("a.b".to_string(), "2".to_string());
    assert!(unflatten_toml_leaves(&bad).is_err());
}

#[test]
fn hotesse_metro_graph_branch_merge_and_toml() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / hotesse
    let s1 = ManifestId(1);
    let s2 = ManifestId(2);
    let s3 = ManifestId(3);
    let s4 = ManifestId(4);
    let s5 = ManifestId(5);
    let s6 = ManifestId(6);

    // Supply out-of-order to verify chronological sorting + tie-breaking
    let scenes = vec![
        SceneInput {
            manifest_id: s4,
            name: "Merge".into(),
            parents: vec![s2, s3],
            first_message_timestamp: 400,
        },
        SceneInput {
            manifest_id: s3,
            name: "Branch B".into(),
            parents: vec![s1],
            first_message_timestamp: 300,
        },
        SceneInput {
            manifest_id: s2,
            name: "Main A".into(),
            parents: vec![s1],
            first_message_timestamp: 200,
        },
        SceneInput {
            manifest_id: s1,
            name: "Intro".into(),
            parents: vec![],
            first_message_timestamp: 100,
        },
        SceneInput {
            manifest_id: s6,
            name: "Post-merge B".into(),
            parents: vec![s4],
            first_message_timestamp: 500,
        },
        SceneInput {
            manifest_id: s5,
            name: "Post-merge A".into(),
            parents: vec![s4],
            first_message_timestamp: 500,
        },
    ];

    let graph = build_metro_graph(&scenes);
    assert_eq!(graph.lane_count, 2);
    assert_eq!(graph.nodes.len(), 6);
    assert_eq!(graph.nodes[0].manifest_id, s1);
    assert_eq!(graph.nodes[0].lane, 0);
    assert_eq!(graph.nodes[1].manifest_id, s2);
    assert_eq!(graph.nodes[1].lane, 0);
    assert_eq!(graph.nodes[2].manifest_id, s3);
    assert_eq!(graph.nodes[2].lane, 1);
    assert_eq!(graph.nodes[3].manifest_id, s4);
    assert_eq!(graph.nodes[3].lane, 0);
    // s5 < s6 tie-break at timestamp 500; s5 takes lane 0, s6 reuses freed lane 1
    assert_eq!(graph.nodes[4].manifest_id, s5);
    assert_eq!(graph.nodes[4].lane, 0);
    assert_eq!(graph.nodes[5].manifest_id, s6);
    assert_eq!(graph.nodes[5].lane, 1);

    let toml_str = graph.to_toml();
    let parsed: MetroGraph = toml::from_str(&toml_str).unwrap();
    assert_eq!(parsed, graph);
}

#[test]
fn cuisinier_renders_all_13_variants_and_escapes_xss() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / cuisinier
    let ast = GenerastNode::freeze(vec![
        GenerastNode::text("<script>alert(1)</script> & \"quotes\""),
        GenerastNode::bold(vec![GenerastNode::text("B")]),
        GenerastNode::italic(vec![GenerastNode::text("I")]),
        GenerastNode::size(1.5, vec![GenerastNode::text("S")]),
        GenerastNode::text_color(0xff0000ff, vec![GenerastNode::text("C")]),
        GenerastNode::ruby("<rt>xss</rt>", vec![GenerastNode::text("漢字")]),
        GenerastNode::boten(vec![GenerastNode::text("点")]),
        GenerastNode::bosen(vec![GenerastNode::text("線")]),
        GenerastNode::indent(2, vec![GenerastNode::text("in")]),
        GenerastNode::low_flying(3, vec![GenerastNode::text("lf")]),
        GenerastNode::wrap(40, vec![GenerastNode::text("wr")]),
        GenerastNode::pill(0x00ff0080, vec![GenerastNode::text("P")]),
    ]);

    let html = render_html(&ast);
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(html.contains("<strong>B</strong>"));
    assert!(html.contains("<em>I</em>"));
    assert!(html.contains("<span style=\"font-size:1.5em\">S</span>"));
    assert!(html.contains("<span style=\"color:rgba(255, 0, 0, 1)\">C</span>"));
    assert!(html.contains("<ruby>漢字<rt>&lt;rt&gt;xss&lt;/rt&gt;</rt></ruby>"));
    assert!(html.contains("<span class=\"alht-boten\">点</span>"));
    assert!(html.contains("<span class=\"alht-bosen\">線</span>"));
    assert!(
        html.contains("<div class=\"alht-indent\" style=\"padding-inline-start:2em\">in</div>")
    );
    assert!(
        html.contains("<div class=\"alht-low-flying\" style=\"padding-inline-end:3em\">lf</div>")
    );
    assert!(html.contains("<div class=\"alht-wrap\" style=\"max-inline-size:40em\">wr</div>"));
    assert!(html.contains(
        "<span class=\"alht-pill\" style=\"background-color:rgba(0, 255, 0, 0.502)\">P</span>"
    ));

    // Non-finite scale must sanitize safely
    let nan_html = render_html(&GenerastNode::size(f32::NAN, vec![GenerastNode::text("x")]));
    assert_eq!(nan_html, "<span style=\"font-size:1em\">x</span>");
}

#[test]
fn exotique_ccfolia_character_and_room_zip_conversion() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / exotique
    let char_json = r##"{
        "kind": "character",
        "data": {
            "name": "探索者太郎",
            "memo": "職業: 探偵",
            "initiative": 12,
            "externalUrl": "https://example.com/char/1",
            "iconUrl": "https://example.com/icon.png",
            "color": "#336699",
            "hideStatus": true,
            "commands": "1d100<={SAN}\nCCB<=70 【目星】",
            "status": [
                { "label": "HP", "value": 11, "max": 12 },
                { "label": "MP", "value": 10, "max": 10 }
            ],
            "params": [
                { "label": "STR", "value": "13" },
                { "label": "DEX", "value": "14" }
            ],
            "faces": [
                { "label": "通常", "iconUrl": "https://example.com/normal.png" }
            ]
        }
    }"##;

    let out = convert_ccfolia_character(char_json).unwrap();
    assert_eq!(out.name, "探索者太郎");
    assert!(out.hide_status);
    assert!(out.profile_toml.contains("[argenterie.character]"));
    assert!(out.profile_toml.contains("[argenterie.profile]"));
    assert!(out.profile_toml.contains("[argenterie.chat-palette]"));
    assert!(out.status_toml.contains("[argenterie.status"));
    assert!(out.status_toml.contains("[argenterie.parameter]"));

    let profile_val: toml::Value = toml::from_str(&out.profile_toml).unwrap();
    assert_eq!(
        profile_val["argenterie"]["character"]["name"].as_str(),
        Some("探索者太郎")
    );
    let status_val: toml::Value = toml::from_str(&out.status_toml).unwrap();
    assert_eq!(
        status_val["argenterie"]["status"]["HP"]["value"].as_integer(),
        Some(11)
    );
    assert_eq!(
        status_val["argenterie"]["parameter"]["STR"].as_str(),
        Some("13")
    );

    // Room ZIP test
    let room_json = serde_json::json!({
        "entities": {
            "room": {
                "r1": {
                    "name": "館の部屋",
                    "background": { "url": "https://example.com/bg.jpg", "width": 1920, "height": 1080 }
                }
            },
            "scenes": {
                "s1": { "name": "玄関", "background": { "url": "https://example.com/hall.jpg" } }
            },
            "items": {
                "p1": { "type": "image", "imageUrl": "https://example.com/panel.png", "x": 10, "y": 20, "width": 6, "height": 6 }
            },
            "characters": {
                "c1": {
                    "name": "NPC花子",
                    "status": [{ "label": "HP", "value": 8, "max": 8 }],
                    "params": [{ "label": "POW", "value": "15" }]
                }
            }
        }
    })
    .to_string();

    let mut zip_buf = Vec::new();
    {
        let mut zw = zip::ZipWriter::new(Cursor::new(&mut zip_buf));
        zw.start_file("__data.json", SimpleFileOptions::default())
            .unwrap();
        zw.write_all(room_json.as_bytes()).unwrap();
        zw.finish().unwrap();
    }

    let tpl = convert_ccfolia_room_zip(&zip_buf).unwrap();
    assert_eq!(tpl.room_name, "館の部屋");
    assert_eq!(tpl.scenes.len(), 1);
    assert_eq!(tpl.scenes[0].name, "玄関");
    assert_eq!(tpl.characters.len(), 1);
    assert_eq!(tpl.characters[0].name, "NPC花子");
    let _: toml::Value = toml::from_str(&tpl.roomdata_toml).unwrap();
    let _: toml::Value = toml::from_str(&tpl.scenes[0].tabletop_toml).unwrap();
    let _: toml::Value = toml::from_str(&tpl.panels_toml).unwrap();
}

#[test]
fn emporter_build_default_room_zip_and_inspect_and_remap_accounts() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / emporter default room ZIP + inspect/remap
    use carte::ManifestDoc;
    use std::io::Read;
    use zip::{CompressionMethod, ZipArchive};

    let owner = uid(1);
    let ext_tins = vec!["a".repeat(64), "b".repeat(64)];
    let zip_bytes = build_default_room_zip(owner, "卓の部屋", &ext_tins).unwrap();

    let mut archive = ZipArchive::new(Cursor::new(&zip_bytes)).unwrap();
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let f = archive.by_index(i).unwrap();
        assert_eq!(f.compression(), CompressionMethod::Stored);
        names.push(f.name().to_string());
    }
    assert!(names.contains(&"manifests/00000000.toml".to_string()));
    assert!(names.contains(&"states/0000000000000001.toml".to_string()));
    assert!(names.contains(&"states/0000000000000002.toml".to_string()));

    let mut m0_str = String::new();
    archive
        .by_name("manifests/00000000.toml")
        .unwrap()
        .read_to_string(&mut m0_str)
        .unwrap();
    let m0_doc = ManifestDoc::parse(ManifestId::ROOT, &m0_str).unwrap();
    let room_auth = &m0_doc.room.as_ref().unwrap().auth;
    assert!(room_auth.eval_r_auth(Some(owner)).can_own());
    assert_eq!(room_auth.postmask.resolve(Some(owner)).raw(), 0b1111_1111);
    assert!(m0_doc.find_state(1).unwrap().binding == BINDING_LOBBY_ROOMDATA);
    assert!(m0_doc.find_state(2).unwrap().binding == BINDING_SCENE_TABLETOP);
    assert_eq!(
        m0_doc.find_channel(1).unwrap().binding,
        "argenterie.scene.log.シーン"
    );
    assert_eq!(
        m0_doc.find_channel(2).unwrap().binding,
        "argenterie.lobby.log.雑談"
    );
    assert_eq!(
        m0_doc.find_channel(3).unwrap().binding,
        "argenterie.lobby.log.情報"
    );

    let mut rd_str = String::new();
    archive
        .by_name("states/0000000000000001.toml")
        .unwrap()
        .read_to_string(&mut rd_str)
        .unwrap();
    assert!(rd_str.contains("卓の部屋"));
    assert!(rd_str.contains("extensions"));
    assert!(rd_str.contains(&"a".repeat(64)));

    // Build a room backup ZIP with a non-speaking owner in manifests + a speaking player + a removed user
    let old_owner = uid(0x11);
    let old_speaker = uid(0x22);
    let old_removed = uid(0x33);
    let new_owner = uid(0xaa);
    let new_speaker = uid(0xbb);
    let ensured_owner = uid(0xcc);

    let mut sample_zip = Vec::new();
    {
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut zw = zip::ZipWriter::new(Cursor::new(&mut sample_zip));

        let m0 = format!(
            r#"[room.auth]
default = 0b0110
"{old_owner}" = 0b0111
"{old_removed}" = 0b0110

[room.postmask]
default = 0b00001111
"{old_owner}" = 0b11111111
"{old_removed}" = 0b00000100
"#,
            old_owner = old_owner.to_hex(),
            old_removed = old_removed.to_hex(),
        );
        zw.start_file("manifests/00000000.toml", opts).unwrap();
        zw.write_all(m0.as_bytes()).unwrap();

        let m1 = format!(
            r#"[meta]
scheme = "argenterie.scene"

[meta.auth]
default = 0b0100
"{old_owner}" = 0b0111
"{old_removed}" = 0b0110

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 1

[state.auth]
default = 0b0110
"{old_speaker}" = 0b0111

[[channel]]
binding = "argenterie.scene.log.main"
ptr = 1

[channel.auth]
default = 0b0110
"{old_removed}" = 0b0111
"#,
            old_owner = old_owner.to_hex(),
            old_speaker = old_speaker.to_hex(),
            old_removed = old_removed.to_hex(),
        );
        zw.start_file("manifests/00000001.toml", opts).unwrap();
        zw.write_all(m1.as_bytes()).unwrap();

        let ch1 = format!(
            r#"address = "0000000100000001"

[[messages]]
head = "000000010000000100000001"
seq = 1
timestamp = 1700000000
entropy = "01010101010101010101010101010101"
account_id = "{old_speaker}"
payload = [104, 105]

[[messages]]
head = "000000010000000100000002"
seq = 2
timestamp = 1700000001
entropy = "02020202020202020202020202020202"
account_id = "{old_removed}"
payload = [98, 121, 101]
"#,
            old_speaker = old_speaker.to_hex(),
            old_removed = old_removed.to_hex(),
        );
        zw.start_file("channels/0000000100000001.toml", opts)
            .unwrap();
        zw.write_all(ch1.as_bytes()).unwrap();

        let acct = format!("\"{}\" = \"Speaker Display\"\n", old_speaker.to_hex());
        zw.start_file("account.toml", opts).unwrap();
        zw.write_all(acct.as_bytes()).unwrap();
        zw.finish().unwrap();
    }

    // inspect_room_zip_accounts finds speaker from account.toml AND non-speaking owner/removed from manifests
    let inspected = inspect_room_zip_accounts(&sample_zip).unwrap();
    assert_eq!(
        inspected.get(&old_speaker.to_hex()).map(String::as_str),
        Some("Speaker Display")
    );
    assert!(inspected.contains_key(&old_owner.to_hex()));
    assert!(inspected.contains_key(&old_removed.to_hex()));

    // remap_room_zip_accounts: remap owner & speaker, remove old_removed (""), and ensure ensured_owner
    let mut mapping = BTreeMap::new();
    mapping.insert(old_owner.to_hex(), new_owner.to_hex());
    mapping.insert(old_speaker.to_hex(), new_speaker.to_hex());
    mapping.insert(old_removed.to_hex(), String::new());

    let remapped_zip = remap_room_zip_accounts(&sample_zip, &mapping, Some(ensured_owner)).unwrap();
    let mut remapped_arch = ZipArchive::new(Cursor::new(&remapped_zip)).unwrap();

    let mut rm0_str = String::new();
    {
        let mut f = remapped_arch.by_name("manifests/00000000.toml").unwrap();
        assert_eq!(f.compression(), CompressionMethod::Stored);
        f.read_to_string(&mut rm0_str).unwrap();
    }
    let rm0_doc = ManifestDoc::parse(ManifestId::ROOT, &rm0_str).unwrap();
    let rm0_auth = &rm0_doc.room.as_ref().unwrap().auth;
    assert!(rm0_auth.r_auth.users.contains_key(&new_owner));
    assert!(!rm0_auth.r_auth.users.contains_key(&old_owner));
    assert!(!rm0_auth.r_auth.users.contains_key(&old_removed));
    assert!(!rm0_auth.postmask.users.contains_key(&old_removed));
    assert!(rm0_auth.eval_r_auth(Some(ensured_owner)).can_own());
    assert_eq!(
        rm0_auth.postmask.resolve(Some(ensured_owner)).raw(),
        0b1111_1111
    );

    let mut rm1_str = String::new();
    remapped_arch
        .by_name("manifests/00000001.toml")
        .unwrap()
        .read_to_string(&mut rm1_str)
        .unwrap();
    let rm1_doc = ManifestDoc::parse(ManifestId(1), &rm1_str).unwrap();
    assert!(rm1_doc.meta_auth().unwrap().users.contains_key(&new_owner));
    assert!(
        !rm1_doc
            .meta_auth()
            .unwrap()
            .users
            .contains_key(&old_removed)
    );
    assert!(
        rm1_doc
            .find_state(1)
            .unwrap()
            .auth
            .users
            .contains_key(&new_speaker)
    );
    assert!(
        !rm1_doc
            .find_channel(1)
            .unwrap()
            .auth
            .users
            .contains_key(&old_removed)
    );

    let mut rch_str = String::new();
    remapped_arch
        .by_name("channels/0000000100000001.toml")
        .unwrap()
        .read_to_string(&mut rch_str)
        .unwrap();
    let rch_val: toml::Value = toml::from_str(&rch_str).unwrap();
    let msgs = rch_val["messages"].as_array().unwrap();
    assert_eq!(
        msgs[0]["account_id"].as_str(),
        Some(new_speaker.to_hex().as_str())
    );
    assert!(msgs[1].get("account_id").is_none());
}

#[test]
fn emporter_exports_standalone_html_and_canonical_message_toml() {
    use orfevre::emporter::{
        ExportMessageTomlInput, ExportedHtmlMessage, ExportedHtmlScene, ExportedHtmlTab,
        StandaloneHtmlExportRequest, export_standalone_html, serialize_message_toml,
    };

    let req = StandaloneHtmlExportRequest {
        page_title: "テスト卓 <script>".into(),
        initial_scene_title: "導入".into(),
        initial_scene_id: "00000000".into(),
        initial_tab_id: "tab-scene-1".into(),
        fallback_title: "テスト卓".into(),
        include_metro: true,
        theme_tokens: BTreeMap::from([("--np-color-primary".into(), "#4f6d8c".into())]),
        log_content_css: ".message-body { white-space: pre-wrap; }".into(),
        scenes: vec![ExportedHtmlScene {
            manifest_id: "00000000".into(),
            name: "導入".into(),
            parents: vec![],
            first_message_timestamp: 1_700_000_000,
            local_tabs: vec![ExportedHtmlTab {
                id: "tab-scene-1".into(),
                name: "シーン".into(),
                messages: vec![
                    ExportedHtmlMessage {
                        speaker: "探索者".into(),
                        emotion: Some("笑顔".into()),
                        time_text: "2026/12/20 15:00".into(),
                        edited: true,
                        icon_id: Some("i0".into()),
                        icon_url: String::new(),
                        body_html: None,
                        ast: Some(vec![
                            GenerastNode::text("1行目\n"),
                            GenerastNode::boten(vec![GenerastNode::text("強調")]),
                        ]),
                        content: String::new(),
                    },
                    ExportedHtmlMessage {
                        speaker: "探索者".into(),
                        emotion: None,
                        time_text: "2026/12/20 15:01".into(),
                        edited: false,
                        icon_id: None,
                        icon_url: "data:image/png;base64,AAAA".into(),
                        body_html: None,
                        ast: None,
                        content: "2件目".into(),
                    },
                ],
            }],
        }],
        global_tabs: vec![ExportedHtmlTab {
            id: "tab-global-1".into(),
            name: "雑談".into(),
            messages: vec![],
        }],
        icons: BTreeMap::from([("i0".into(), "data:image/png;base64,AAAA".into())]),
    };

    let html = export_standalone_html(&req);
    assert!(html.contains("<title>テスト卓 &lt;script&gt;</title>"));
    assert!(html.contains("class=\"message-body\""));
    assert!(html.contains("1行目\n<span class=\"alht-boten\">強調</span>"));
    assert!(html.contains("id=\"alht-metro-popover\""));
    // Deduplicated avatar icon appears once in <style>, referenced by class on both messages
    assert_eq!(html.matches("data:image/png;base64,AAAA").count(), 1);
    assert!(
        html.contains(".alht-ico-0 { background-image: url(\"data:image/png;base64,AAAA\"); }")
    );
    assert_eq!(html.matches("alht-avatar-img alht-ico-0").count(), 2);
    // Inactive global tab uses proper CSS class without trailing "false"
    assert!(!html.contains("alht-export-tab-btnfalse"));
    assert!(html.contains(
        "<button type=\"button\" class=\"alht-export-tab-btn\" aria-pressed=\"false\" data-tab-target=\"tab-global-1\">雑談</button>"
    ));

    let msg_toml = serialize_message_toml(&ExportMessageTomlInput {
        head: "000000000000000100000001".into(),
        timestamp: 1_700_000_000,
        entropy: "a".repeat(32),
        user_id: String::new(),
        speaker: "探索者".into(),
        content: "hello".into(),
        icon: None,
        picture: None,
        emotion: Some("笑顔".into()),
        reply_to: None,
        attachments: vec![carte::MessageAttachment {
            tin: "b".repeat(64),
            name: "a|b.png".into(),
            mime: Some("image/png".into()),
        }],
        staging: None,
        locks: BTreeMap::new(),
        extensions: None,
    })
    .unwrap();
    let parsed: toml::Value = toml::from_str(&msg_toml).unwrap();
    assert_eq!(parsed["message"]["speaker"].as_str(), Some("探索者"));
    assert_eq!(
        parsed["message"]["attachments"][0]["name"].as_str(),
        Some("a|b.png")
    );
}
