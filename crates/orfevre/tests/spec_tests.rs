//! Specification tests for `orfevre` (`carte`, `garcon`, `hotesse`, `cuisinier`, `exotique`, `emporter`).

use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Write};

use alhalte_core::{Address64, Entropy, Head96, ManifestId, RoomId, UserId};
use orfevre::carte::{
    BINDING_CHARACTER_PROFILE, BINDING_CHARACTER_SECRET, BINDING_CHARACTER_STATUS,
    BINDING_LOBBY_LOG_PREFIX, BINDING_LOBBY_ROOMDATA, BINDING_SCENE_LOG_PREFIX,
    BINDING_SCENE_TABLETOP, GenerastNode, SCHEME_CHARACTER, SCHEME_SCENE, flatten_toml_leaves,
    unflatten_toml_leaves,
};
use orfevre::cuisinier::{from_json, render_html, to_json};
use orfevre::emporter::{
    CharacterExport, ExportMessage, LogTabExport, RoomExportInput, SceneExportInput,
    build_default_room_zip, export_room_html, export_room_toml, export_scene_html,
    export_scene_toml, inspect_room_zip_accounts, remap_room_zip_accounts,
};
use orfevre::exotique::{convert_ccfolia_character, convert_ccfolia_room_zip};
use orfevre::garcon::{
    ChannelCache, RawChannelMessage, ReconcileAction, StateCache, StateDeltaOutcome,
};
use orfevre::hotesse::{MetroGraph, SceneInput, build_metro_graph};
use zip::write::SimpleFileOptions;

fn uid(b: u8) -> UserId {
    UserId::from_raw([b; 16])
}

fn entropy(b: u8) -> Entropy {
    Entropy::from_raw([b; 16])
}

fn head(manifest: u32, channel: u32, seq: u32) -> Head96 {
    Head96::new(ManifestId(manifest), channel, seq)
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
        b"\"Alice\""
    );
    assert_eq!(leaves.get("argenterie.character.hp").unwrap(), b"12");
    assert_eq!(leaves.get("argenterie.character.active").unwrap(), b"true");
    assert!(leaves.contains_key("argenterie.character.\"dot.key\".score"));
    assert_eq!(leaves.get("argenterie.empty").unwrap(), b"{}");

    let reconstructed = unflatten_toml_leaves(&leaves).unwrap();
    let orig_val: toml::Value = toml::from_str(input).unwrap();
    let round_val: toml::Value = toml::from_str(&reconstructed).unwrap();
    assert_eq!(orig_val, round_val);

    // Conflicting scalar vs table key must fail cleanly.
    let mut bad = BTreeMap::new();
    bad.insert("a".to_string(), b"1".to_vec());
    bad.insert("a.b".to_string(), b"2".to_vec());
    assert!(unflatten_toml_leaves(&bad).is_err());
}

#[test]
fn garcon_channel_conflict_reconcile_and_rewind() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / garcon channel conflict archival
    let mut cache = ChannelCache::new();
    let msg1 = RawChannelMessage {
        head: head(1, 1, 1),
        timestamp: 100,
        entropy: entropy(1),
        user_id: uid(1),
        payload: b"[message]\ncontent = \"first\"\n".to_vec(),
    };
    let msg2 = RawChannelMessage {
        head: head(1, 1, 2),
        timestamp: 101,
        entropy: entropy(2),
        user_id: uid(1),
        payload: b"[message]\ncontent = \"second\"\n".to_vec(),
    };

    cache
        .ingest_messages(&[msg1, msg2], &BTreeMap::new(), &HashSet::new())
        .unwrap();
    assert_eq!(cache.local_head_seq(), 2);
    assert_eq!(
        cache.reconcile_server_head(5),
        ReconcileAction::Catchup { fetch_after: 2 }
    );

    let prev_cache = cache.resolved_cache().to_string();
    let action = cache.reconcile_server_head(1);
    match action {
        ReconcileAction::ConflictRewound {
            archive_key,
            fetch_after,
        } => {
            assert!(archive_key.starts_with(".conflict-"));
            assert_eq!(archive_key.len(), ".conflict-".len() + 8);
            assert_eq!(fetch_after, 0);
            assert_eq!(cache.local_head_seq(), 0);
            assert_eq!(cache.conflicts().get(&archive_key).unwrap(), &prev_cache);
            assert!(cache.resolved_cache().is_empty());
        }
        other => panic!("expected ConflictRewound, got {other:?}"),
    }
}

#[test]
fn garcon_channel_overwrap_edit_delete_insert_locks_and_ownership() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / garcon OverwrapMap + locks + ownership
    let alice = uid(0xaa);
    let bob = uid(0xbb);
    let gm = uid(0xcc);
    let mut owners = HashSet::new();
    owners.insert(gm);

    let lock_addr = Address64::new(ManifestId(1), 2);
    let mut locks = BTreeMap::new();
    let mut snap_entries = BTreeMap::new();
    snap_entries.insert("hp".to_string(), "12".to_string());
    snap_entries.insert("name".to_string(), "\"Alice\"".to_string());
    locks.insert((lock_addr, 7), snap_entries);

    let h1 = head(1, 1, 1);
    let h2 = head(1, 1, 2);
    let future_h = head(1, 1, 99);

    let messages = vec![
        // seq 1: Alice posts message with lock snapshot 7
        RawChannelMessage {
            head: h1,
            timestamp: 1000,
            entropy: entropy(1),
            user_id: alice,
            payload: format!(
                "[message]\ncontent = \"initial\"\n[message.lock.snap]\n\"{}\" = 7\n",
                lock_addr.to_hex()
            )
            .into_bytes(),
        },
        // seq 2: Bob posts message
        RawChannelMessage {
            head: h2,
            timestamp: 1001,
            entropy: entropy(2),
            user_id: bob,
            payload: b"[message]\ncontent = \"bob msg\"\n".to_vec(),
        },
        // seq 3: Bob tries to edit Alice's message -> IGNORED (not author, not owner)
        RawChannelMessage {
            head: head(1, 1, 3),
            timestamp: 1002,
            entropy: entropy(3),
            user_id: bob,
            payload: format!("[message]\nop = \"edit\"\ntarget = \"{}\"\ncontent = \"hijack\"\n", h1.to_hex()).into_bytes(),
        },
        // seq 4: Alice edits h1 -> APPLIED
        RawChannelMessage {
            head: head(1, 1, 4),
            timestamp: 1003,
            entropy: entropy(4),
            user_id: alice,
            payload: format!(
                "[message]\nop = \"edit\"\ntarget = \"{}\"\ncontent = \"edited once\"\n[message.lock.snap]\n\"{}\" = 7\n",
                h1.to_hex(),
                lock_addr.to_hex()
            )
            .into_bytes(),
        },
        // seq 5: GM (channel owner) edits h1 again -> APPLIED (overwrites previous edit)
        RawChannelMessage {
            head: head(1, 1, 5),
            timestamp: 1004,
            entropy: entropy(5),
            user_id: gm,
            payload: format!(
                "[message]\nedit = \"{}\"\ncontent = \"edited twice\"\n[message.lock.snap]\n\"{}\" = 7\n",
                h1.to_hex(),
                lock_addr.to_hex()
            )
            .into_bytes(),
        },
        // seq 6: Bob deletes h2 -> APPLIED
        RawChannelMessage {
            head: head(1, 1, 6),
            timestamp: 1005,
            entropy: entropy(6),
            user_id: bob,
            payload: format!("[message]\ndelete = \"{}\"\n", h2.to_hex()).into_bytes(),
        },
        // seq 7: Bob tries to edit already-deleted h2 -> IGNORED (stays deleted)
        RawChannelMessage {
            head: head(1, 1, 7),
            timestamp: 1006,
            entropy: entropy(7),
            user_id: bob,
            payload: format!("[message]\nedit = \"{}\"\ncontent = \"resurrect?\"\n", h2.to_hex()).into_bytes(),
        },
        // seq 8: Future target -> IGNORED
        RawChannelMessage {
            head: head(1, 1, 8),
            timestamp: 1007,
            entropy: entropy(8),
            user_id: gm,
            payload: format!("[message]\nedit = \"{}\"\ncontent = \"future\"\n", future_h.to_hex()).into_bytes(),
        },
        // seq 9: Insert C targeting h1 (directly above h1)
        RawChannelMessage {
            head: head(1, 1, 9),
            timestamp: 1008,
            entropy: entropy(9),
            user_id: alice,
            payload: format!("[message]\ninsert = \"{}\"\ncontent = \"insert C\"\n", h1.to_hex()).into_bytes(),
        },
        // seq 10: Insert D targeting h1 (latest insert takes slot directly above h1: [C, D, h1])
        RawChannelMessage {
            head: head(1, 1, 10),
            timestamp: 1009,
            entropy: entropy(10),
            user_id: bob,
            payload: format!("[message]\nop = \"insert\"\ntarget = \"{}\"\ncontent = \"insert D\"\n", h1.to_hex()).into_bytes(),
        },
    ];

    let mut cache = ChannelCache::new();
    let resolved = cache.ingest_messages(&messages, &locks, &owners).unwrap();

    // Visible messages: [insert C (seq 9), insert D (seq 10), h1 (edited twice)]; h2 is deleted!
    assert_eq!(resolved.len(), 3);
    assert_eq!(resolved[0].head, head(1, 1, 9));
    assert_eq!(resolved[1].head, head(1, 1, 10));
    assert_eq!(resolved[2].head, h1);
    assert_eq!(resolved[2].user_id, alice);
    assert_eq!(resolved[2].timestamp, 1000);
    assert_eq!(resolved[2].entropy, entropy(5));
    assert!(resolved[2].combined_toml.contains("edited twice"));
    assert!(
        resolved[2]
            .combined_toml
            .contains(&format!("[message.lock.{}]", lock_addr.to_hex()))
    );
    assert_eq!(resolved[2].locks[&lock_addr]["hp"], "12");

    // OverwrapMap checks: h1 = Some(edited), h2 = None (deleted)
    assert!(matches!(cache.overwrap().get(&h1), Some(Some(_))));
    assert!(matches!(cache.overwrap().get(&h2), Some(None)));

    // Combined cache ends with \n\n and separates messages with \n\n
    assert!(cache.resolved_cache().ends_with("\n\n"));
    assert!(cache.resolved_cache().contains("insert C"));
    assert!(cache.resolved_cache().contains("insert D"));
    assert!(!cache.resolved_cache().contains("resurrect?"));
}

#[test]
fn garcon_state_cache_lww_incrn_mismatch_and_delta_buffer() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / garcon state cache
    let mut state = StateCache::new();
    let mut initial = BTreeMap::new();
    initial.insert("a".into(), b"1".to_vec());
    initial.insert("b".into(), b"2".to_vec());
    state.apply_read(10, 5, initial);
    assert_eq!(state.incrn(), Some(10));
    assert_eq!(state.seq(), 5);
    assert!(!state.awaiting_read());

    // Sequential delta (seq 6) applies immediately
    let mut set6 = BTreeMap::new();
    set6.insert("a".into(), b"10".to_vec());
    assert_eq!(
        state.apply_delta(10, 6, set6, vec!["b".into()]),
        StateDeltaOutcome::Applied
    );
    assert_eq!(state.seq(), 6);
    assert_eq!(state.get("a"), Some(b"10".as_slice()));
    assert_eq!(state.get("b"), None);

    // Sequence gap (seq 8 != 7) triggers NeedsRead and clears cache
    let mut set8 = BTreeMap::new();
    set8.insert("x".into(), b"eight".to_vec());
    assert_eq!(
        state.apply_delta(10, 8, set8, vec![]),
        StateDeltaOutcome::NeedsRead
    );
    assert!(state.awaiting_read());
    assert!(state.entries().is_empty());

    // Subsequent deltas while awaiting_read are Buffered (even out-of-order seq 7, and wrong incrn)
    let mut set7 = BTreeMap::new();
    set7.insert("x".into(), b"seven".to_vec());
    set7.insert("y".into(), b"from7".to_vec());
    assert_eq!(
        state.apply_delta(10, 7, set7, vec![]),
        StateDeltaOutcome::Buffered
    );
    let mut stale_incrn = BTreeMap::new();
    stale_incrn.insert("x".into(), b"wrong_incrn".to_vec());
    assert_eq!(
        state.apply_delta(99, 9, stale_incrn, vec![]),
        StateDeltaOutcome::Buffered
    );

    // apply_read at read_seq=6 replays matching incrn=10 deltas with seq > 6 in ascending seq order
    let mut read_entries = BTreeMap::new();
    read_entries.insert("a".into(), b"10".to_vec());
    state.apply_read(10, 6, read_entries);
    assert!(!state.awaiting_read());
    assert!(state.pending_deltas().is_empty());
    assert_eq!(state.seq(), 8);
    assert_eq!(state.get("x"), Some(b"eight".as_slice())); // seq 8 beats seq 7
    assert_eq!(state.get("y"), Some(b"from7".as_slice()));

    // Incarnation change also triggers NeedsRead
    assert_eq!(
        state.apply_delta(11, 1, BTreeMap::new(), vec![]),
        StateDeltaOutcome::NeedsRead
    );
    assert!(state.awaiting_read());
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
fn emporter_scene_and_room_toml_and_html_export() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / emporter
    let alice = uid(1);
    let room_id = RoomId::from_u64(0x42).unwrap();
    let s1 = SceneExportInput {
        manifest_id: ManifestId(1),
        name: "Scene <One>".into(),
        parents: vec![],
        first_message_timestamp: 1_700_000_000,
        manifest_toml: String::new(),
        tabletop_toml: String::new(),
        tabs: vec![
            LogTabExport {
                name: "main".into(),
                messages: vec![ExportMessage {
                    head: head(1, 1, 1),
                    timestamp: 1_700_000_000,
                    user_id: alice,
                    speaker: "Alice".into(),
                    icon_url: Some("https://example.com/alice.png".into()),
                    content_ast: vec![GenerastNode::bold(vec![GenerastNode::text(
                        "Hello <World>",
                    )])],
                    raw_toml: String::new(),
                }],
            },
            LogTabExport {
                name: "secret".into(),
                messages: vec![ExportMessage {
                    head: head(1, 2, 1),
                    timestamp: 1_700_000_060,
                    user_id: alice,
                    speaker: "Mal".into(),
                    icon_url: Some("javascript:alert(1)".into()),
                    content_ast: vec![GenerastNode::text("Whisper")],
                    raw_toml: String::new(),
                }],
            },
        ],
    };

    let s2 = SceneExportInput {
        manifest_id: ManifestId(2),
        name: "Scene Two".into(),
        parents: vec![ManifestId(1)],
        first_message_timestamp: 1_700_000_120,
        manifest_toml: String::new(),
        tabletop_toml: String::new(),
        tabs: vec![],
    };

    let chars = vec![CharacterExport {
        manifest_id: ManifestId(10),
        name: "Alice".into(),
        icon_url: Some("https://example.com/alice.png".into()),
        profile_toml: "[argenterie.character]\nname = \"Alice\"\n".into(),
        status_toml: "[argenterie.status]\ninitiative = 10\n".into(),
    }];

    // Scene TOML
    let scene_toml = export_scene_toml(&s1).unwrap();
    assert!(scene_toml.files.contains_key("manifest.toml"));
    assert!(scene_toml.files.contains_key("tabletop.toml"));
    assert!(scene_toml.files.contains_key("log/main.toml"));
    assert!(scene_toml.files.contains_key("log/secret.toml"));

    // Scene HTML
    let scene_html = export_scene_html(&s1, &chars).unwrap();
    assert!(scene_html.starts_with("<!DOCTYPE html>"));
    assert!(scene_html.contains("2023-11-14 22:13:20 UTC"));
    assert!(scene_html.contains("<strong>Hello &lt;World&gt;</strong>"));
    assert!(scene_html.contains("https://example.com/alice.png"));
    assert!(!scene_html.contains("javascript:alert(1)"));
    assert!(scene_html.contains("<script>"));
    assert!(scene_html.contains("data-tab-target="));

    // Room TOML + HTML
    let room = RoomExportInput {
        room_id,
        name: "Test Room".into(),
        roomdata_toml: String::new(),
        scenes: vec![s1, s2],
        characters: chars,
    };

    let room_toml = export_room_toml(&room).unwrap();
    assert!(room_toml.files.contains_key("roomdata.toml"));
    assert!(room_toml.files["roomdata.toml"].contains(&format!("room_id = \"{room_id}\"")));
    assert_eq!(room_id.to_string(), "AAAAAAABC");
    assert!(room_toml.files.contains_key("metrograph.toml"));
    assert!(
        room_toml
            .files
            .contains_key("scenes/00000001/log/main.toml")
    );
    assert!(
        room_toml
            .files
            .contains_key("characters/0000000a/profile.toml")
    );
    let mg: MetroGraph = toml::from_str(&room_toml.files["metrograph.toml"]).unwrap();
    assert_eq!(mg.nodes.len(), 2);
    assert_eq!(mg.edges.len(), 1);

    let room_html = export_room_html(&room).unwrap();
    assert!(room_html.contains("<svg class=\"alht-metro-svg\""));
    assert!(room_html.contains("data-scene-target=\"scene-00000001\""));
    assert!(room_html.contains("data-scene-target=\"scene-00000002\""));
    assert!(room_html.contains("Scene &lt;One&gt;"));
}

#[test]
fn emporter_build_default_room_zip_and_inspect_and_remap_accounts() {
    // spec: ARCHITECTURE.md / Cutlery / orfevre / emporter default room ZIP + inspect/remap
    use alhalte_core::ManifestDoc;
    use std::io::Read;
    use zip::{CompressionMethod, ZipArchive};

    let owner = uid(1);
    let zip_bytes = build_default_room_zip(owner, "卓の部屋").unwrap();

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
    assert!(rd_str.contains("jargon.presets"));
    assert!(rd_str.contains("coc6"));
    assert!(rd_str.contains("jargon.custom_tins"));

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
