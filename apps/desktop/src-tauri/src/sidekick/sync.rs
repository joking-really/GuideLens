//! Zero-server E2E encrypted folder sync (OneDrive/Dropbox/Google Drive/iCloud)
//! using scrypt + AES-256-GCM with per-device JSON files and 60-day deletion tombstones.

use crate::brain::secrets::SecretStore;
use crate::db::{unix_now, DbState};
use crate::types::{SidekickFactDto, SidekickItemDto, SyncStatusDto};
use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use rand::RngCore;
use scrypt::{scrypt, Params as ScryptParams};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub const SYNC_SUBDIR: &str = "GuideLens Sync";
pub const SYNC_HEADER_FILE: &str = "sync.json";
pub const TOMBSTONE_RETENTION_SECS: i64 = 60 * 86_400;
const SYNC_CHECK_PLAINTEXT: &str = "guidelens-sync-v1";
const MIN_PASSPHRASE_LEN: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SealedEnvelope {
    iv: String,
    data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SyncHeaderFile {
    version: u32,
    kdf: String,
    salt: String,
    check: SealedEnvelope,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DeviceSyncPayload {
    version: u32,
    device_id: String,
    updated_at: i64,
    items: Vec<SidekickItemDto>,
    facts: Vec<SidekickFactDto>,
    tombstones: BTreeMap<String, i64>,
}

pub fn derive_sync_key(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let params = ScryptParams::new(14, 8, 1, 32)
        .map_err(|e| format!("Invalid scrypt params: {}", e))?;
    let mut key = [0u8; 32];
    scrypt(passphrase.as_bytes(), salt, &params, &mut key)
        .map_err(|e| format!("Key derivation failed: {}", e))?;
    Ok(key)
}

fn seal_json<T: Serialize>(key: &[u8; 32], value: &T, aad: &str) -> Result<SealedEnvelope, String> {
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|e| format!("Failed to init AES-GCM cipher: {}", e))?;
    let mut iv_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv_bytes);
    let nonce = Nonce::from_slice(&iv_bytes);
    let plaintext = serde_json::to_vec(value)
        .map_err(|e| format!("Failed to serialize sync payload: {}", e))?;
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: &plaintext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "AES-GCM encryption failed".to_string())?;
    Ok(SealedEnvelope {
        iv: BASE64.encode(iv_bytes),
        data: BASE64.encode(ciphertext),
    })
}

fn unseal_json<T: for<'de> Deserialize<'de>>(
    key: &[u8; 32],
    env: &SealedEnvelope,
    aad: &str,
) -> Result<T, String> {
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|e| format!("Failed to init AES-GCM cipher: {}", e))?;
    let iv_bytes = BASE64
        .decode(env.iv.trim())
        .map_err(|_| "Invalid sync IV".to_string())?;
    if iv_bytes.len() != 12 {
        return Err("Invalid sync IV length".to_string());
    }
    let ciphertext = BASE64
        .decode(env.data.trim())
        .map_err(|_| "Invalid sync ciphertext".to_string())?;
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&iv_bytes),
            Payload {
                msg: &ciphertext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "Wrong passphrase or corrupted sync file".to_string())?;
    serde_json::from_slice(&plaintext)
        .map_err(|e| format!("Failed to decode sync JSON: {}", e))
}

pub fn generate_device_id() -> String {
    let mut buf = [0u8; 6];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

fn sync_root_dir(folder: &str) -> PathBuf {
    Path::new(folder.trim()).join(SYNC_SUBDIR)
}

/// Initializes or joins an encrypted sync folder with the user's passphrase,
/// storing only the derived 32-byte key in `SecretStore` (Windows Credential Manager).
pub fn setup_sync_folder(
    folder: &str,
    passphrase: &str,
    secrets: &SecretStore,
) -> Result<(), String> {
    let clean_folder = folder.trim();
    if clean_folder.is_empty() {
        return Err("Sync folder path must not be empty".to_string());
    }
    if passphrase.chars().count() < MIN_PASSPHRASE_LEN {
        return Err(format!(
            "Sync passphrase must be at least {} characters",
            MIN_PASSPHRASE_LEN
        ));
    }

    let root = sync_root_dir(clean_folder);
    fs::create_dir_all(&root).map_err(|e| format!("Failed to create sync dir: {}", e))?;
    let header_path = root.join(SYNC_HEADER_FILE);

    let key = if header_path.exists() {
        let raw = fs::read_to_string(&header_path)
            .map_err(|e| format!("Failed to read sync.json: {}", e))?;
        let header: SyncHeaderFile = serde_json::from_str(&raw)
            .map_err(|e| format!("Damaged sync.json: {}", e))?;
        let salt = BASE64
            .decode(header.salt.trim())
            .map_err(|_| "Invalid sync salt".to_string())?;
        let candidate = derive_sync_key(passphrase, &salt)?;
        let check: String = unseal_json(&candidate, &header.check, "check")?;
        if check != SYNC_CHECK_PLAINTEXT {
            return Err("Passphrase does not match this sync folder".to_string());
        }
        candidate
    } else {
        let mut salt = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        let fresh_key = derive_sync_key(passphrase, &salt)?;
        let check = seal_json(&fresh_key, &SYNC_CHECK_PLAINTEXT.to_string(), "check")?;
        let header = SyncHeaderFile {
            version: 1,
            kdf: "scrypt".to_string(),
            salt: BASE64.encode(salt),
            check,
        };
        let json = serde_json::to_string_pretty(&header)
            .map_err(|e| format!("Failed to serialize sync.json: {}", e))?;
        fs::write(&header_path, json).map_err(|e| format!("Failed to write sync.json: {}", e))?;
        fresh_key
    };

    secrets.set_sync_key(&hex::encode(key))
}

fn load_sync_key(secrets: &SecretStore) -> Result<[u8; 32], String> {
    let hex_key = secrets
        .get_sync_key()?
        .ok_or_else(|| "Sync key not configured. Run sync setup first.".to_string())?;
    let bytes = hex::decode(hex_key.trim())
        .map_err(|_| "Stored sync key is corrupted".to_string())?;
    if bytes.len() != 32 {
        return Err("Stored sync key has invalid length".to_string());
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Runs a full CRDT LWW merge + encrypted write for this device and reads all peer device files.
pub fn run_sync_now(
    db: &DbState,
    secrets: &SecretStore,
    folder: &str,
    device_id: &str,
) -> Result<SyncStatusDto, String> {
    let now = unix_now();
    let key = load_sync_key(secrets)?;
    let root = sync_root_dir(folder);
    fs::create_dir_all(&root).map_err(|e| format!("Failed to open sync dir: {}", e))?;

    let _ = db.prune_old_tombstones(now - TOMBSTONE_RETENTION_SECS);

    let local_items = db.list_sidekick_items(None)?;
    let local_facts = db.list_sidekick_facts()?;
    let mut tombs = db.list_tombstones()?;

    let mut items_map: HashMap<String, SidekickItemDto> =
        local_items.into_iter().map(|i| (i.id.clone(), i)).collect();
    let mut facts_map: HashMap<String, SidekickFactDto> =
        local_facts.into_iter().map(|f| (f.id.clone(), f)).collect();

    let mut peer_devices = 0usize;
    let mut items_merged = 0usize;

    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !fname.ends_with(".enc.json") {
                continue;
            }
            let peer_id = fname.trim_end_matches(".enc.json");
            if peer_id == device_id {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(env) = serde_json::from_str::<SealedEnvelope>(&raw) else {
                continue;
            };
            let Ok(peer) = unseal_json::<DeviceSyncPayload>(&key, &env, peer_id) else {
                continue;
            };
            peer_devices += 1;

            for (tkey, ts) in peer.tombstones {
                let prev = tombs.get(&tkey).copied().unwrap_or(0);
                if ts > prev {
                    tombs.insert(tkey.clone(), ts);
                    let _ = db.upsert_tombstone(&tkey, ts);
                }
            }

            for remote_item in peer.items {
                let tkey = format!("item:{}", remote_item.id);
                if let Some(&del_ts) = tombs.get(&tkey) {
                    if del_ts >= remote_item.updated_at {
                        continue;
                    }
                }
                let should_take = match items_map.get(&remote_item.id) {
                    None => true,
                    Some(cur) => remote_item.updated_at > cur.updated_at,
                };
                if should_take {
                    db.upsert_sidekick_item(&remote_item)?;
                    items_map.insert(remote_item.id.clone(), remote_item);
                    items_merged += 1;
                }
            }

            for remote_fact in peer.facts {
                let tkey = format!("fact:{}", remote_fact.id);
                if let Some(&del_ts) = tombs.get(&tkey) {
                    if del_ts >= remote_fact.updated_at {
                        continue;
                    }
                }
                let should_take = match facts_map.get(&remote_fact.id) {
                    None => true,
                    Some(cur) => remote_fact.updated_at > cur.updated_at,
                };
                if should_take {
                    db.upsert_sidekick_fact(&remote_fact)?;
                    facts_map.insert(remote_fact.id.clone(), remote_fact);
                    items_merged += 1;
                }
            }
        }
    }

    // Apply tombstones to local items/facts if a peer deleted them more recently
    for (tkey, del_ts) in &tombs {
        if let Some(id) = tkey.strip_prefix("item:") {
            if let Some(cur) = items_map.get(id) {
                if *del_ts >= cur.updated_at {
                    let _ = db.delete_sidekick_item(id, *del_ts);
                    items_map.remove(id);
                }
            }
        } else if let Some(id) = tkey.strip_prefix("fact:") {
            if let Some(cur) = facts_map.get(id) {
                if *del_ts >= cur.updated_at {
                    let _ = db.delete_sidekick_fact(id, *del_ts);
                    facts_map.remove(id);
                }
            }
        }
    }

    let payload = DeviceSyncPayload {
        version: 1,
        device_id: device_id.to_string(),
        updated_at: now,
        items: items_map.into_values().collect(),
        facts: facts_map.into_values().collect(),
        tombstones: tombs,
    };
    let sealed = seal_json(&key, &payload, device_id)?;
    let out_file = root.join(format!("{}.enc.json", device_id));
    let out_json = serde_json::to_string(&sealed)
        .map_err(|e| format!("Failed to encode sync file: {}", e))?;
    fs::write(&out_file, out_json)
        .map_err(|e| format!("Failed to write device sync file: {}", e))?;

    Ok(SyncStatusDto {
        enabled: true,
        configured: true,
        folder_path: Some(folder.to_string()),
        device_id: Some(device_id.to_string()),
        last_sync_at: Some(now),
        peer_devices,
        items_merged,
        error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn encrypted_sync_merges_two_devices_and_rejects_wrong_passphrase() {
        let sync_tmp = tempdir().unwrap();
        let db1_tmp = tempdir().unwrap();
        let db2_tmp = tempdir().unwrap();
        let sync_dir = sync_tmp.path().to_string_lossy().into_owned();

        let db1 = DbState::open(&db1_tmp.path().join("d1.db")).unwrap();
        let db2 = DbState::open(&db2_tmp.path().join("d2.db")).unwrap();
        let sec1 = SecretStore::new_memory();
        let sec2 = SecretStore::new_memory();
        let sec_bad = SecretStore::new_memory();

        setup_sync_folder(&sync_dir, "correct-horse-pass", &sec1).unwrap();
        assert!(setup_sync_folder(&sync_dir, "wrong-passphrase", &sec_bad).is_err());
        setup_sync_folder(&sync_dir, "correct-horse-pass", &sec2).unwrap();

        let now = unix_now();
        db1.upsert_sidekick_item(&SidekickItemDto {
            id: "rem-sync-1".to_string(),
            kind: "reminder".to_string(),
            title: "Buy coffee beans".to_string(),
            notes: None,
            status: "open".to_string(),
            due_at: Some(2_000_000_000),
            repeat_rule: None,
            snoozed_until: None,
            priority: 1,
            source: "user".to_string(),
            created_at: now - 60,
            updated_at: now - 60,
            completed_at: None,
            last_reminded_at: None,
        })
        .unwrap();

        let s1 = run_sync_now(&db1, &sec1, &sync_dir, "dev-a").unwrap();
        assert_eq!(s1.peer_devices, 0);

        let s2 = run_sync_now(&db2, &sec2, &sync_dir, "dev-b").unwrap();
        assert_eq!(s2.peer_devices, 1);
        assert_eq!(s2.items_merged, 1);
        let d2_items = db2.list_sidekick_items(None).unwrap();
        assert_eq!(d2_items.len(), 1);
        assert_eq!(d2_items[0].title, "Buy coffee beans");

        // Deleting on device B propagates tombstone to device A
        assert!(db2.delete_sidekick_item("rem-sync-1", now).unwrap());
        run_sync_now(&db2, &sec2, &sync_dir, "dev-b").unwrap();
        run_sync_now(&db1, &sec1, &sync_dir, "dev-a").unwrap();
        assert!(db1.list_sidekick_items(None).unwrap().is_empty());
    }
}
