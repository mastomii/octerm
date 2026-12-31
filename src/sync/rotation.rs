//! Re-key the frozen cloud snapshot, not the local model. Keep revisions and tombstones intact.
use super::{api::ApiError, crypto::*, SyncState};
use crate::vault;
use ml_kem::kem::{Decapsulate, DecapsulationKey, Encapsulate, EncapsulationKey};
use ml_kem::{KeyExport, MlKem768, TryKeyInit};
use serde_json::{json, Value};

fn field<'a>(v: &'a Value, name: &str) -> Result<&'a str, String> {
    v[name]
        .as_str()
        .ok_or_else(|| format!("Missing vault field: {name}"))
}

fn sealed(bytes: &[u8]) -> Result<String, String> {
    let plain = b64(bytes);
    let protected = vault::seal(&plain);
    if protected == plain {
        return Err("Cannot protect the sync key on this device.".into());
    }
    Ok(protected)
}

impl SyncState {
    // Persist before registration: a lost response must never strand an enrolled device.
    pub fn ensure_recipient(
        &mut self,
        save: impl FnOnce(&Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.recipient_seed.is_empty() {
            let mut next = self.clone();
            next.recipient_seed = sealed(&random::<64>())?;
            save(&next)?;
            *self = next;
        }
        Ok(())
    }

    fn recipient(&self) -> Result<DecapsulationKey<MlKem768>, String> {
        let seed = unb64(&vault::open(&self.recipient_seed))?;
        Ok(DecapsulationKey::<MlKem768>::from_seed(
            seed.as_slice()
                .try_into()
                .map_err(|_| "Invalid device key")?,
        ))
    }

    fn accept(&mut self, v: &Value, key: Key) -> Result<(), String> {
        let epoch = v["epoch"].as_i64().ok_or("Invalid vault version")?;
        if epoch < self.epoch.max(1) || (epoch > 1 && field(v, "digest")? != sha256_hex(&key)) {
            return Err("Vault key verification failed.".into());
        }
        if self.vault_key()? != key {
            self.key = sealed(&key)?;
        }
        self.epoch = epoch;
        Ok(())
    }

    pub fn refresh_vault(&mut self) -> Result<(), ApiError> {
        let w = self.worker();
        if w.version()? < 6 {
            if self.epoch > 1 {
                return Err(ApiError::Other(
                    "Update the sync server before syncing this vault.".into(),
                ));
            }
            return Ok(());
        }
        let v = w.post("/v1/vault/status", &json!({}))?;
        if v["pending"] == true {
            return Err(ApiError::Other(
                "Finish Rotate vault key on the main device to resume sync.".into(),
            ));
        }
        let epoch = v["epoch"]
            .as_i64()
            .ok_or_else(|| "Missing vault version".to_string())?;
        let mut key = self.vault_key()?;
        if epoch > self.epoch.max(1) && v["digest"] != sha256_hex(&key) {
            let (ct, blob) = v["envelope"]
                .as_str()
                .and_then(|s| s.split_once('.'))
                .ok_or_else(|| {
                    "Use Unlock vault key with your recovery key to resume sync.".to_string()
                })?;
            let ct = ml_kem::Ciphertext::<MlKem768>::try_from(unb64(ct)?.as_slice())
                .map_err(|_| "Invalid device envelope".to_string())?;
            let ss = self.recipient()?.decapsulate(&ct);
            key = key_from(&open(
                &key_from(ss.as_slice())?,
                &format!("vault/{epoch}/{}", self.device_id),
                blob,
            )?)?;
        }
        self.accept(&v, key)?;
        if v["pub"].is_null() {
            let public = b64(&self.recipient()?.encapsulation_key().to_bytes());
            let proof = seal(
                &key,
                &format!("register/{epoch}/{}/{public}", self.device_id),
                &[0; 32],
            );
            self.worker()
                .post("/v1/vault/register", &json!({"pub":public,"proof":proof}))?;
        }
        Ok(())
    }

    pub fn unlock_vault(&mut self, recovery: &str) -> Result<(), String> {
        let (auth, wrap) = recovery_parts(&recovery_parse(recovery)?);
        let v = self
            .worker()
            .post("/v1/vault/unlock", &json!({"auth":auth}))
            .map_err(|e| e.to_string())?;
        self.accept(
            &v,
            key_from(&open(&wrap, "recovery", field(&v, "wrapped")?)?)?,
        )
    }

    pub fn rotate_vault(&mut self, recovery: &str, target: &str) -> Result<(), String> {
        if self.worker().version()? < 6 {
            return Err("Update the sync server before rotating the vault key.".into());
        }
        self.unlock_vault(recovery)?;
        let (auth, wrap) = recovery_parts(&recovery_parse(recovery)?);
        let w = self.worker();
        let post = |path: &str, b: Value| w.post(path, &b).map_err(|e| e.to_string());
        let old = self.vault_key()?;
        let next = new_key();
        let protected = sealed(&next)?;
        let epoch = self.epoch + 1;
        let start = post("/v1/vault/begin", json!({"auth":auth,"target":target}))?;
        let job = field(&start, "job")?;
        let mut keys = Vec::new();
        for r in start["recipients"].as_array().ok_or("Missing recipients")? {
            let id = field(r, "device")?;
            let public = field(r, "pub")?;
            open(
                &old,
                &format!("register/{}/{id}/{public}", self.epoch),
                field(r, "proof")?,
            )?;
            let ek = EncapsulationKey::<MlKem768>::new_from_slice(&unb64(public)?)
                .map_err(|_| "Invalid device key")?;
            let (ct, ss) = ek.encapsulate_with_rng(&mut rand::rng());
            let blob = seal(
                &key_from(ss.as_slice())?,
                &format!("vault/{epoch}/{id}"),
                &next,
            );
            let proof = seal(&next, &format!("register/{epoch}/{id}/{public}"), &[0; 32]);
            keys.push(json!({"device":id,"proof":proof,"envelope":format!("{}.{blob}",b64(ct.as_slice()))}));
        }
        let mut since = 0;
        loop {
            let page = post("/v1/vault/page", json!({"job":job,"since":since}))?;
            let rows = page["items"].as_array().ok_or("Invalid vault page")?;
            if rows.is_empty() {
                break;
            }
            let mut items = Vec::with_capacity(rows.len());
            for row in rows {
                since = row["rev"]
                    .as_i64()
                    .filter(|r| *r > since)
                    .ok_or("Invalid vault revision")?;
                let aad = format!("{}/{}", field(row, "kind")?, field(row, "id")?);
                let plain = open(&old, &aad, field(row, "blob")?)?;
                items.push(json!({"rev":since,"blob":seal(&next,&aad,&plain)}));
            }
            post("/v1/vault/stage", json!({"job":job,"items":items}))?;
        }
        post(
            "/v1/vault/commit",
            json!({"job":job,"keys":keys,"auth":auth,"wrapped":seal(&wrap,"recovery",&next),"digest":sha256_hex(&next)}),
        )?;
        self.key = protected;
        self.epoch = epoch;
        Ok(())
    }
}
