//! Unit and integration tests for `apporter`.

use std::collections::BTreeMap;
use std::fs;

use alhalte_banquette::import_room_zip;
use alhalte_core::config::BanquetteConfig;
use alhalte_core::{Address64, ManifestId, TinId, UserId};
use apporter::{
    ChannelBuildOptions, build_ccfolia_channel, convert_ccfolia_character,
    escape_frozen_roll_field, extract_ccfolia_assets, format_frozen_roll, inspect_ccfolia_logs,
    pack_room_dir, parse_ccfolia_log_json, write_extracted_assets,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

#[test]
fn frozen_roll_escaping_and_formatting() {
    // spec: apporter frozen_roll syntax {{roll|<cmd>|<result>|<flags>}}
    assert_eq!(escape_frozen_roll_field("a|b}c\\d\ne"), r"a\|b\}c\\d\ne");
    let formatted = format_frozen_roll(
        "1d100<=50 【正気度ロール】",
        "(1D100<=50) ＞ 46 ＞ 成功",
        "success",
        false,
    );
    assert_eq!(
        formatted,
        "{{roll|1d100<=50 【正気度ロール】|(1D100<=50) ＞ 46 ＞ 成功|success}}"
    );
    let secret = format_frozen_roll(
        "s1d100<=30",
        "(1D100<=30) ＞ 99 ＞ 致命的失敗",
        "fumble",
        true,
    );
    assert_eq!(
        secret,
        "{{roll|s1d100<=30|(1D100<=30) ＞ 99 ＞ 致命的失敗|fumble,secret}}"
    );
}

#[test]
fn extract_assets_computes_blake3_tin_and_deduplicates() {
    // spec: ARCHITECTURE.md / cellar blake3 256bit CAS
    let png_bytes = b"\x89PNG\r\n\x1a\nfake-png-body";
    let expected_tin = TinId::hash_bytes(png_bytes);
    let data_url = format!("data:image/png;base64,{}", STANDARD.encode(png_bytes));

    let raw_json = serde_json::json!({
        "messages": [],
        "images": {
            "orig_hash_a": data_url,
            "orig_hash_b": data_url,
        }
    })
    .to_string();

    let log = parse_ccfolia_log_json(&raw_json).unwrap();
    let assets = extract_ccfolia_assets(&[log]).unwrap();
    assert_eq!(assets.len(), 2);

    let tmp = tempfile::tempdir().unwrap();
    let manifest = write_extracted_assets(&assets, tmp.path()).unwrap();
    assert_eq!(manifest.hash_to_tin.len(), 2);
    assert_eq!(manifest.hash_to_tin["orig_hash_a"], expected_tin.to_hex());
    assert_eq!(manifest.hash_to_tin["orig_hash_b"], expected_tin.to_hex());
    // Deduplicated by TinId on disk
    assert_eq!(manifest.assets.len(), 1);
    let out_file = tmp.path().join(&manifest.assets[0].filename);
    assert_eq!(fs::read(&out_file).unwrap(), png_bytes);
}

#[test]
fn ccfolia_channel_and_pack_roundtrip_into_banquette_import() {
    // spec: ARCHITECTURE.md / maitre-d import-room & banquette backup ZIP format
    let owner = UserId([0x11; 16]);
    let log_json = r##"{
      "messages": [
        {
          "name": "明石 永愛",
          "color": "#607d8b",
          "text": "1d100<=50 【正気度ロール】",
          "type": "text",
          "extend": {
            "roll": {
              "result": "(1D100<=50) ＞ 46 ＞ 成功",
              "dices": [{"value": 46, "kind": "normal", "faces": 100}],
              "secret": false,
              "success": true,
              "failure": false,
              "critical": false,
              "fumble": false
            }
          },
          "edited": false,
          "channel": "main",
          "channelName": "main",
          "createdAt": 1782563267855,
          "updatedAt": 1782563267855,
          "iconImage": "abc"
        },
        {
          "name": "KP",
          "color": "#c61f00",
          "text": "導入の描写です。",
          "type": "text",
          "extend": {},
          "edited": false,
          "channel": "main",
          "channelName": "main",
          "createdAt": 1782563115529,
          "updatedAt": 1782563115529,
          "iconImage": null
        },
        {
          "name": "KP",
          "color": "#9e9e9e",
          "text": "雑談メッセージ",
          "type": "text",
          "extend": {},
          "edited": false,
          "channel": "other",
          "channelName": "other",
          "createdAt": 1782563200000,
          "updatedAt": 1782563200000,
          "iconImage": null
        }
      ],
      "images": {}
    }"##;

    let log = parse_ccfolia_log_json(log_json).unwrap();
    let report = inspect_ccfolia_logs(&[("sample.json".to_string(), log.clone())]);
    assert_eq!(report.channels["main"], 2);
    assert_eq!(report.channels["other"], 1);
    assert_eq!(report.missing_image_hashes, vec!["abc".to_string()]);

    let ch_addr = Address64::new(ManifestId(1), 1);
    let mut opts = ChannelBuildOptions::new(ch_addr);
    opts.include_channels = vec!["main".to_string()];
    opts.account_id = Some(owner);
    opts.speaker_map
        .insert("明石 永愛".to_string(), ManifestId(2));

    let ch_doc = build_ccfolia_channel(&[log], &opts).unwrap();
    assert_eq!(ch_doc.messages.len(), 2);
    // Chronologically sorted by createdAt: KP first, then Akashi
    assert_eq!(ch_doc.messages[0].seq, 1);
    assert_eq!(ch_doc.messages[0].timestamp, 1782563115);
    assert_eq!(ch_doc.messages[1].seq, 2);
    let second_payload = std::str::from_utf8(&ch_doc.messages[1].payload).unwrap();
    assert!(second_payload.contains("character_id = \"00000002\""));
    assert!(
        second_payload
            .contains("{{roll|1d100<=50 【正気度ロール】|(1D100<=50) ＞ 46 ＞ 成功|success}}")
    );

    // Build a full room directory and validate packing + banquette import_room_zip
    let room_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(room_dir.path().join("manifests")).unwrap();
    fs::create_dir_all(room_dir.path().join("states")).unwrap();
    fs::create_dir_all(room_dir.path().join("channels")).unwrap();

    let owner_hex = owner.to_hex();
    let m0 = format!(
        r#"[room.auth]
default = 0b0110
"{owner_hex}" = 0b0111

[room.postmask]
default = 0b00001111
"{owner_hex}" = 0b11111111

[[state]]
binding = "argenterie.lobby.roomdata"
ptr = 1

[state.auth]
default = 0b0110
"{owner_hex}" = 0b0111

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 2

[state.auth]
default = 0b0110
"{owner_hex}" = 0b0111
"#
    );
    let m1 = format!(
        r#"[meta]
scheme = "argenterie.scene"
name = "導入"
parents = ["00000000"]

[meta.auth]
default = 0b0110
"{owner_hex}" = 0b0111

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 1

[state.auth]
default = 0b0110
"{owner_hex}" = 0b0111

[[channel]]
binding = "argenterie.scene.log.main"
ptr = 1

[channel.auth]
default = 0b0110
"{owner_hex}" = 0b0111
"#
    );
    let m2 = format!(
        r#"[meta]
scheme = "argenterie.character"
name = "明石 永愛"

[meta.auth]
default = 0b0110
"{owner_hex}" = 0b0111

[[state]]
binding = "argenterie.character.profile"
ptr = 1

[state.auth]
default = 0b0110
"{owner_hex}" = 0b0111
"#
    );

    fs::write(room_dir.path().join("manifests/00000000.toml"), m0).unwrap();
    fs::write(room_dir.path().join("manifests/00000001.toml"), m1).unwrap();
    fs::write(room_dir.path().join("manifests/00000002.toml"), m2).unwrap();

    let rd_toml = toml::to_string(&serde_json::json!({
        "address": "0000000000000001",
        "entries": {
            "name": "テスト卓",
            "extensions": "[\"frozen_roll\", \"coc6\", \"cccl\", \"aozora\"]",
        }
    }))
    .unwrap();
    fs::write(
        room_dir.path().join("states/0000000000000001.toml"),
        rd_toml,
    )
    .unwrap();
    fs::write(
        room_dir
            .path()
            .join(format!("channels/{}.toml", ch_addr.to_hex())),
        ch_doc.to_toml().unwrap(),
    )
    .unwrap();

    let mut accounts = BTreeMap::new();
    accounts.insert(owner_hex, "KP".to_string());
    fs::write(
        room_dir.path().join("account.toml"),
        toml::to_string(&accounts).unwrap(),
    )
    .unwrap();

    let zip_bytes = pack_room_dir(room_dir.path(), false).unwrap();
    let db_dir = tempfile::tempdir().unwrap();
    let db_path = db_dir.path().join("room.db");
    let import_report =
        import_room_zip(&db_path, &BanquetteConfig::default(), owner, &zip_bytes).unwrap();
    assert_eq!(import_report.manifests, 3);
    assert_eq!(import_report.states, 1);
    assert_eq!(import_report.messages, 2);
}

#[test]
fn convert_ccfolia_character_works_directly_from_apporter() {
    let json = r#"{"kind":"character","data":{"name":"探索者A","status":[{"label":"HP","value":12,"max":12}]}}"#;
    let out = convert_ccfolia_character(json).unwrap();
    assert_eq!(out.name, "探索者A");
    assert!(out.status_toml.contains("HP"));
}

#[test]
fn parse_ccfolia_log_tolerates_trailing_commas() {
    let raw = r#"{
      "messages": [
        {
          "name": "KP",
          "text": "カンマ入り, ] } テスト",
          "channel": "main",
          "channelName": "main",
          "createdAt": 1700000000000,
        },
      ],
      "images": {},
    }"#;
    let parsed = parse_ccfolia_log_json(raw).unwrap();
    assert_eq!(parsed.messages.len(), 1);
    assert_eq!(parsed.messages[0].text, "カンマ入り, ] } テスト");
}
