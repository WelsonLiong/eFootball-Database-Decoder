use efootball_database_decoder::container::{
    extract_keys_from_exe, get_key_variants, unpack_container, xorshift128_xor,
};
use efootball_database_decoder::db_exporter::{
    extract_database, find_efootball_install, ALL_TABLES, ExtractOptions,
};
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::Write;
use std::path::Path;

#[test]
fn test_container_roundtrip_all_variants() {
    let variants = get_key_variants();
    let samples: [&[u8]; 4] = [
        b"AAAAAAAAAAAAAAAA",
        b"BBBBBBBBBBBBBBBBB",
        b"CCCCCCCCCCCCCCCCCC",
        b"Player.bin test payload 0123456789 XYZ!",
    ];

    for (&variant, &consts) in &variants {
        let flag1 = 0x20 | variant;
        for flag2 in [0x01u8, 0x02, 0x83, 0xD3] {
            for &sample in &samples {
                let mut payload = if (flag2 & 1) != 0 {
                    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
                    enc.write_all(sample).unwrap();
                    enc.finish().unwrap()
                } else {
                    sample.to_vec()
                };
                if ((flag2 >> 1) & 1) != 0 {
                    payload = xorshift128_xor(
                        &payload,
                        payload.len() as u32,
                        sample.len() as u32,
                        consts,
                    );
                }
                let mut blob = Vec::with_capacity(16 + payload.len());
                blob.extend_from_slice(&[0xFF, flag1, flag2]);
                blob.extend_from_slice(b"WESYS");
                blob.extend_from_slice(&(payload.len() as u32).to_le_bytes());
                blob.extend_from_slice(&(sample.len() as u32).to_le_bytes());
                blob.extend_from_slice(&payload);

                let (hdr, out) = unpack_container(&blob).unwrap();
                assert_eq!(hdr.variant(), variant);
                assert_eq!(hdr.flag2, flag2);
                assert_eq!(out.as_slice(), sample);
            }
        }
    }
}

#[test]
fn test_extract_keys_and_all_22_tables() {
    let game_dir = Path::new(r"E:\SteamLibrary\steamapps\common\eFootball");
    if !game_dir.exists() {
        return;
    }

    let exe = game_dir.join(r"eFootball\Binaries\Win64\eFootball.exe");
    let info = extract_keys_from_exe(&exe).unwrap();
    assert_eq!(info.variants_int, get_key_variants());

    assert!(find_efootball_install().is_some());

    let tmp = std::env::temp_dir().join("efdb_rust_test_out");
    let _ = std::fs::remove_dir_all(&tmp);

    let opts = ExtractOptions {
        export_csv: true,
        export_json: true,
        export_txt: true,
        export_raw_bin: true,
        tables: None,
        include_japanese: false,
        include_all_raw_bins: false,
        auto_load_keys: true,
    };
    let res = extract_database(game_dir, &tmp, &opts, |_, _| {}).unwrap();
    assert!(*res.counts.get("players").unwrap() > 30_000);
    assert!(*res.counts.get("teams").unwrap() > 900);
    for &(key, _) in ALL_TABLES {
        let cnt = res.counts.get(key).copied().unwrap_or(0);
        assert!(cnt > 0, "Expected rows for table {key}");
        assert!(tmp.join("csv").join(format!("{key}.csv")).is_file());
        assert!(tmp.join("json").join(format!("{key}.json")).is_file());
        assert!(tmp.join("txt").join(format!("{key}.txt")).is_file());
    }

    let _ = std::fs::remove_dir_all(&tmp);
}
