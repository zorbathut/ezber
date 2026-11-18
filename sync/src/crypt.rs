//! Device-side encryption: the server keeps only what this module seals, and never sees a password, a key or a plaintext. Pure functions; the keys live in memory in `Zeroizing`.
//!
//! - **From the password** (`password_keys`): `salt = SHA-256("ezber-salt-v2" ‖ user ‖ 0 ‖ account salt)`, the account salt 16 random bytes drawn when the account is set up or its password changed (`AccountSalt`); `stretched = argon2id(password, salt)` at this format's fixed cost (`CRYPT_ARGON2_*`), 64 bytes; `auth = HMAC-SHA-256(stretched, "ezber-auth")`, the secret a device signs in with; `kek = HMAC-SHA-256(stretched, "ezber-kek")`, the key that seals the account's key.
//! - **The account's key** (`MasterKey`): 32 random bytes made by the device that sets the account up, kept on the server only sealed under `kek` (`MasterKey::wrap`). Every other key is `HMAC-SHA-256(MK, label)` (`AccountKeys`): one for records, one that names files' links, one for snapshots and manifests, and a key-check value by which a device tells whether its key is the account's.
//! - **Records** (`record_seal`): events and links, padded to a multiple of `CRYPT_RECORD_BLOCK` and sealed with XChaCha20-Poly1305 under the record key with a random nonce, bound to their id by the associated data.
//! - **Files** (`blob_seal`): sealed under a key made from the file itself (`blob_key_media`, `blob_key_personal`) with a fixed nonce, and named by a hash of what was sealed (`blob_id`), so that the server checks every upload against its name without reading it.
//!
//! Every parameter is a constant of this format: nothing the server says can lower a cost or choose a key.

use chacha20poly1305::aead::{Aead, AeadInOut, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use sha3::Sha3_256;
use zeroize::Zeroizing;

/// argon2id's memory, in KiB: 64 MiB, the cost that makes each guess at a password expensive to whoever holds the server's data. Part of the format: a device never takes a cost from elsewhere.
pub const CRYPT_ARGON2_MEMORY_KIB: u32 = 64 * 1024;
/// argon2id's passes over its memory.
pub const CRYPT_ARGON2_PASSES: u32 = 3;
/// argon2id's lanes.
pub const CRYPT_ARGON2_LANES: u32 = 1;

/// Records are padded to a multiple of this, so that their sizes tell only roughly how long they are.
pub const CRYPT_RECORD_BLOCK: usize = 256;

/// The first byte of an event's plaintext: the version of what follows (an `EventWire` as JSON).
pub const CRYPT_EVENT_VERSION: u8 = 1;

const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;

/// The length of a key-check value.
pub const CRYPT_KEY_CHECK_LEN: usize = 16;

/// A 32-byte key, wiped from memory when dropped.
pub type Key = Zeroizing<[u8; 32]>;

/// Something sealed did not open: damaged, altered, or sealed under another key or for another id. Which, cannot be told, by design.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("it does not open with this key: damaged, altered, or sealed under another key")]
pub struct CryptRefused;

fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac =
        <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes a key of any length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

fn sha3_256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha3_256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

/// Fills `bytes` from the operating system's random source.
pub fn random_fill(bytes: &mut [u8]) {
    getrandom::fill(bytes).expect("the operating system's random source failed");
}

fn aead(key: &[u8; 32]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(key.into())
}

/// Seals `plaintext` under `key` with a random nonce: `nonce ‖ ciphertext ‖ tag`.
fn seal_random_nonce(key: &[u8; 32], associated: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let mut nonce = [0u8; NONCE_LEN];
    random_fill(&mut nonce);
    let sealed = aead(key)
        .encrypt(
            &XNonce::from(nonce),
            chacha20poly1305::aead::Payload {
                msg: plaintext,
                aad: associated,
            },
        )
        .expect("sealing a buffer in memory cannot fail");
    let mut out = Vec::with_capacity(NONCE_LEN + sealed.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    out
}

/// Opens what `seal_random_nonce` sealed.
fn open_random_nonce(
    key: &[u8; 32],
    associated: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CryptRefused> {
    if sealed.len() < NONCE_LEN + TAG_LEN {
        return Err(CryptRefused);
    }
    let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
    let nonce = XNonce::try_from(nonce).expect("split at the nonce's length");
    aead(key)
        .decrypt(
            &nonce,
            chacha20poly1305::aead::Payload {
                msg: ciphertext,
                aad: associated,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| CryptRefused)
}

/// The length of an account's salt (`account_salt_random`).
pub const CRYPT_ACCOUNT_SALT_LEN: usize = 16;

/// An account's salt: random, drawn by the device that sets the account up and anew by each password change, and kept by the server in clear for devices signing in. It makes `auth` and the key that wraps the account's key differ between two accounts of the same name and password (on two servers, or one account before and after it is set up again), and stops a dictionary made ahead for a common name.
pub type AccountSalt = [u8; CRYPT_ACCOUNT_SALT_LEN];

/// A new account salt.
pub fn account_salt_random() -> AccountSalt {
    let mut salt = [0u8; CRYPT_ACCOUNT_SALT_LEN];
    random_fill(&mut salt);
    salt
}

/// The salt a server gives for a name it holds no account set up of (unknown, or waiting for its first device): made from a secret of the server's and the name, so that it is the same at every asking and shaped as a real one, and the answer tells neither whether the name exists nor whether its account is set up.
pub fn salt_fake(server_secret: &[u8], user: &str) -> AccountSalt {
    hmac_sha256(server_secret, &[b"ezber-salt-fake", user.as_bytes()])[..CRYPT_ACCOUNT_SALT_LEN]
        .try_into()
        .expect("16 of 32 bytes")
}

/// The salt argon2id stretches a user's password with: the user's name and the account's salt, so that another user's salt, or another account's, is no use.
pub fn password_salt(user: &str, account_salt: &AccountSalt) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"ezber-salt-v2")
        .chain_update(user.as_bytes())
        .chain_update([0])
        .chain_update(account_salt)
        .finalize()
        .into()
}

/// The password stretched by argon2id at this format's cost (`CRYPT_ARGON2_*`), 64 bytes. Slow on purpose: about a second on a phone.
pub fn password_stretch(
    user: &str,
    account_salt: &AccountSalt,
    password: &str,
) -> Zeroizing<[u8; 64]> {
    let params = argon2::Params::new(
        CRYPT_ARGON2_MEMORY_KIB,
        CRYPT_ARGON2_PASSES,
        CRYPT_ARGON2_LANES,
        Some(64),
    )
    .expect("the format's parameters are valid");
    let argon2 = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut stretched = Zeroizing::new([0u8; 64]);
    argon2
        .hash_password_into(
            password.as_bytes(),
            &password_salt(user, account_salt),
            &mut *stretched,
        )
        .expect("argon2id with valid parameters and a salt of 32 bytes cannot fail");
    stretched
}

/// What a password gives a device.
pub struct PasswordKeys {
    /// The secret a device signs in with, as the server compares it (its hash, `protocol::protocol_secret_hash`).
    pub auth: Key,
    /// Seals the account's key (`MasterKey::wrap`).
    pub kek: Key,
}

impl PasswordKeys {
    /// The keys `stretched` splits into: each an HMAC of it under a label of its own, so that knowing `auth`, as the server does at every request, tells nothing of `kek`.
    pub fn of_stretched(stretched: &[u8; 64]) -> PasswordKeys {
        PasswordKeys {
            auth: Zeroizing::new(hmac_sha256(stretched, &[b"ezber-auth"])),
            kek: Zeroizing::new(hmac_sha256(stretched, &[b"ezber-kek"])),
        }
    }

    /// `auth` as it is sent: lowercase hexadecimal, as the HTTP Basic password.
    pub fn auth_text(&self) -> Zeroizing<String> {
        Zeroizing::new(hex::encode(*self.auth))
    }
}

/// The user's password stretched and split (`password_stretch`, `PasswordKeys::of_stretched`).
pub fn password_keys(user: &str, account_salt: &AccountSalt, password: &str) -> PasswordKeys {
    PasswordKeys::of_stretched(&password_stretch(user, account_salt, password))
}

/// The account's key, from which every key that seals the account's data is made (`AccountKeys`).
pub struct MasterKey(Key);

impl MasterKey {
    /// A new key, for an account being set up.
    pub fn random() -> MasterKey {
        let mut key = Zeroizing::new([0u8; 32]);
        random_fill(&mut *key);
        MasterKey(key)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> MasterKey {
        MasterKey(Zeroizing::new(bytes))
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    fn wrap_associated(user: &str, account_salt: &AccountSalt) -> Vec<u8> {
        [
            b"ezber-mk-v2".as_slice(),
            user.as_bytes(),
            b"\0",
            account_salt,
        ]
        .concat()
    }

    /// The key sealed under `kek`, for the user `user` under the account salt `account_salt`, as the server keeps it: `nonce ‖ ciphertext ‖ tag`.
    pub fn wrap(&self, kek: &[u8; 32], user: &str, account_salt: &AccountSalt) -> Vec<u8> {
        seal_random_nonce(
            kek,
            &MasterKey::wrap_associated(user, account_salt),
            &*self.0,
        )
    }

    /// The key `wrap` sealed; refused when `kek` is not the one it was sealed under (another password), the user or the account salt is another (a key wrapped before the account was set up again, handed out with today's salt), or the bytes were altered.
    pub fn unwrap(
        kek: &[u8; 32],
        user: &str,
        account_salt: &AccountSalt,
        wrapped: &[u8],
    ) -> Result<MasterKey, CryptRefused> {
        let opened = open_random_nonce(
            kek,
            &MasterKey::wrap_associated(user, account_salt),
            wrapped,
        )?;
        let bytes: [u8; 32] = opened.as_slice().try_into().map_err(|_| CryptRefused)?;
        Ok(MasterKey::from_bytes(bytes))
    }

    /// The keys made from this one.
    pub fn keys(&self) -> AccountKeys {
        let key = |label: &[u8]| Zeroizing::new(hmac_sha256(&*self.0, &[label]));
        let check = hmac_sha256(&*self.0, &[b"ezber-key-check"]);
        AccountKeys {
            record: key(b"ezber-record-key"),
            index: key(b"ezber-index-key"),
            file: key(b"ezber-file-key"),
            check: check[..CRYPT_KEY_CHECK_LEN]
                .try_into()
                .expect("16 of 32 bytes"),
        }
    }
}

/// The keys made from the account's key (`MasterKey::keys`).
pub struct AccountKeys {
    /// Seals events and links (`record_seal`).
    pub record: Key,
    /// Names links (`link_id`).
    pub index: Key,
    /// Makes the keys of snapshots and manifests (`blob_key_personal`).
    pub file: Key,
    /// Kept by the server beside the wrapped key, so that a device can tell whether its key is the account's without the server learning anything of the key.
    pub check: [u8; CRYPT_KEY_CHECK_LEN],
}

/// Pads `plaintext` to the next multiple of `CRYPT_RECORD_BLOCK` and seals it under `key` with a random nonce and `associated` data: `nonce ‖ ciphertext ‖ tag`. The padding is a 0x80 byte and then zeros, always at least the 0x80, so that a plaintext already a multiple of the block grows by a whole block and the padding can be taken off without doubt.
pub fn record_seal(key: &[u8; 32], associated: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let padded_len = (plaintext.len() / CRYPT_RECORD_BLOCK + 1) * CRYPT_RECORD_BLOCK;
    let mut padded = Zeroizing::new(Vec::with_capacity(padded_len));
    padded.extend_from_slice(plaintext);
    padded.push(0x80);
    padded.resize(padded_len, 0);
    seal_random_nonce(key, associated, &padded)
}

/// Opens what `record_seal` sealed, and takes the padding off; refused unless it opens and the padding is exactly as `record_seal` makes it.
pub fn record_open(
    key: &[u8; 32],
    associated: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CryptRefused> {
    let mut padded = open_random_nonce(key, associated, sealed)?;
    if padded.is_empty() || padded.len() % CRYPT_RECORD_BLOCK != 0 {
        return Err(CryptRefused);
    }
    let end = padded
        .iter()
        .rposition(|byte| *byte != 0)
        .ok_or(CryptRefused)?;
    if padded[end] != 0x80 || padded.len() - end > CRYPT_RECORD_BLOCK {
        return Err(CryptRefused);
    }
    padded.truncate(end);
    Ok(padded)
}

/// The associated data of an event's record: the event's id, which travels in clear beside it, so that a record cannot be passed off under another id.
pub fn event_associated(event_id: &str) -> Vec<u8> {
    [b"event\0".as_slice(), event_id.as_bytes()].concat()
}

/// The associated data of a link's record, bound to the link's id (`link_id`).
pub fn link_associated(link_id: &str) -> Vec<u8> {
    [b"link\0".as_slice(), link_id.as_bytes()].concat()
}

/// The id of the link to the file of `kind` (`FileKind::word`) named `name`: an HMAC under the index key, so that a device finds the link by the file's name and the server learns neither.
pub fn link_id(index_key: &[u8; 32], kind: &str, name: &str) -> String {
    hex::encode(hmac_sha256(
        index_key,
        &[b"file\0", kind.as_bytes(), b"\0", name.as_bytes()],
    ))
}

/// The key of a media file: from its content alone, so that the same picture from two users is the same blob (convergent encryption). Whoever holds the exact bytes can therefore tell that some user on the server has them.
pub fn blob_key_media(plaintext: &[u8]) -> Key {
    Zeroizing::new(sha3_256(&[b"ezber-blob-key", plaintext]))
}

/// The key of a snapshot or a manifest: from its content and the account's file key, so that it is the same on each of the user's devices and unrelated to any other user's.
pub fn blob_key_personal(file_key: &[u8; 32], plaintext: &[u8]) -> Key {
    Zeroizing::new(hmac_sha256(file_key, &[plaintext]))
}

/// Seals a file in place under `key` with an all-zero nonce: `ciphertext ‖ tag`. A fixed nonce is safe here, and only here, because the key is made from the plaintext (`blob_key_media`, `blob_key_personal`): a key never seals two different plaintexts, so a nonce is never reused under a key with other content. It also makes the sealing deterministic, which lets one blob serve every device that holds the file.
pub fn blob_seal(key: &[u8; 32], mut plaintext: Vec<u8>) -> Vec<u8> {
    aead(key)
        .encrypt_in_place(&XNonce::default(), &[], &mut plaintext)
        .expect("sealing a buffer in memory cannot fail");
    plaintext
}

/// Opens in place what `blob_seal` sealed.
pub fn blob_open(key: &[u8; 32], mut sealed: Vec<u8>) -> Result<Vec<u8>, CryptRefused> {
    aead(key)
        .decrypt_in_place(&XNonce::default(), &[], &mut sealed)
        .map_err(|_| CryptRefused)?;
    Ok(sealed)
}

/// A blob's id: a hash of what is stored (the ciphertext), so that the server checks every upload against its id and nothing else can be put under it.
pub fn blob_id(sealed: &[u8]) -> String {
    hex::encode(sha3_256(&[b"ezber-blob-id", sealed]))
}

/// Whether `id` is a blob id: 64 lowercase hexadecimal digits.
pub fn blob_id_valid(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Compares two byte strings in time that depends on their lengths only, not on where they first differ.
pub fn bytes_equal_constant_time(a: &[u8], b: &[u8]) -> bool {
    subtle::ConstantTimeEq::ct_eq(a, b).into()
}

#[cfg(test)]
mod tests {
    //! The vectors were computed apart from this module: SHA-256, SHA3-256 and HMAC by Python's `hashlib` and `hmac`, argon2id by OpenSSL 3.6 (`openssl kdf ... ARGON2ID`), and XChaCha20-Poly1305 as HChaCha20 written out by hand around the `cryptography` package's ChaCha20-Poly1305, itself checked against draft-irtf-cfrg-xchacha-03's test vector.

    use super::*;

    fn h(text: &str) -> Vec<u8> {
        hex::decode(text).unwrap()
    }

    fn key(text: &str) -> [u8; 32] {
        h(text).try_into().unwrap()
    }

    const USER: &str = "test-user";
    const PASSWORD: &str = "correct horse battery";
    const KEK: &str = "5cea831421b80a0ed706155da5e164f3f774937de7ce9420cb39476d5784d68b";
    const ACCOUNT_SALT: [u8; 16] = [
        0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xab, 0xac, 0xad, 0xae,
        0xaf,
    ];
    const MK: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const MK_WRAPPED: &str = "6465666768696a6b6c6d6e6f707172737475767778797a7b8c0906a8c58011b63ffae6a0e68dad43ded40a8313124cad406a40ab3c39ec31b882115e93dc7ad175809782f33c3542";
    const EVENT_RECORD: &str = "c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedf90b651e29e947e5fe2eca5d4f079f00a66eb4a05c84e2568c7ccca597824804e23684fdd952d765108bd89613911e021afbadd1da400d604b345730cd4b86cda9f5ece7d641252b1f5ca4a98fefcc959643de87edd4811d04acbaeb0af848ad94491990ef6fac6796b4e018e033f52fe8c65f2985214ca82a5b584f0a75ee9569cf272fece617b1ac036f87af2ede55dacf6dfacc56cd0d14704d8d4106f4110d0e5073ead424b54caa38859de369fe28b8d3228f60e24f6d7ccc3df963a652ccd10319dcbf808a2fc577afca66e5729a538eb27177ebeb80f8eb98f69b2ab8bfabd70232ee362a29fdc30fb59cfec6ba431b7500d92a5f0c0cebcfcc8b2ca60eaf79a224758cd74753b934264d73958";

    #[test]
    fn the_password_is_stretched_and_split_as_the_vectors_say() {
        assert_eq!(
            hex::encode(password_salt(USER, &ACCOUNT_SALT)),
            "e4bfb33082baf14dc8c9dc0aa87cefb3d1ab32a03078bfc95c4b07129bd51be1"
        );
        let stretched = password_stretch(USER, &ACCOUNT_SALT, PASSWORD);
        assert_eq!(
            hex::encode(*stretched),
            "a52080e7b785482e30bf4a1785d56daa969c68c0d6cb7c6a86174a15b8396180f64256e07ed631374b027285b7094caa2c20a59882d11323e94a4b3d1334b78d"
        );
        let keys = PasswordKeys::of_stretched(&stretched);
        // What joining and changing the password call, end to end.
        let joined = password_keys(USER, &ACCOUNT_SALT, PASSWORD);
        assert_eq!((*joined.auth, *joined.kek), (*keys.auth, *keys.kek));
        assert_eq!(
            *keys.auth_text(),
            "1bcc4619563089d3598412ed2580d5fd01cef3ccfbacab57d9103bdd3f9ff5fa"
        );
        assert_eq!(hex::encode(*keys.kek), KEK);
        // Another user with the same password and salt, or the same user under another account salt (a reset, another server), gets other keys.
        assert_ne!(
            *password_keys("test-other", &ACCOUNT_SALT, PASSWORD).auth,
            *keys.auth
        );
        assert_ne!(*password_keys(USER, &[0; 16], PASSWORD).auth, *keys.auth);
    }

    #[test]
    fn the_account_key_opens_only_with_its_password_and_user_and_unaltered() {
        let opened = MasterKey::unwrap(&key(KEK), USER, &ACCOUNT_SALT, &h(MK_WRAPPED)).unwrap();
        assert_eq!(hex::encode(opened.bytes()), MK);
        let mut other_kek = key(KEK);
        other_kek[0] ^= 1;
        assert!(
            MasterKey::unwrap(&other_kek, USER, &ACCOUNT_SALT, &h(MK_WRAPPED)).is_err(),
            "another password"
        );
        assert!(
            MasterKey::unwrap(&key(KEK), "test-other", &ACCOUNT_SALT, &h(MK_WRAPPED)).is_err(),
            "another user"
        );
        assert!(
            MasterKey::unwrap(&key(KEK), USER, &[0; 16], &h(MK_WRAPPED)).is_err(),
            "another account salt: an account set up again"
        );
        let wrapped = h(MK_WRAPPED);
        for at in [0, 23, 24, 55, wrapped.len() - 1] {
            let mut tampered = wrapped.clone();
            tampered[at] ^= 1;
            assert!(
                MasterKey::unwrap(&key(KEK), USER, &ACCOUNT_SALT, &tampered).is_err(),
                "byte {at} altered"
            );
        }
        assert!(
            MasterKey::unwrap(
                &key(KEK),
                USER,
                &ACCOUNT_SALT,
                &wrapped[..wrapped.len() - 1]
            )
            .is_err()
        );
        assert!(MasterKey::unwrap(&key(KEK), USER, &ACCOUNT_SALT, &[]).is_err());
        // Wrapped here, it opens again, under a nonce of its own each time.
        let mk = MasterKey::random();
        let (one, two) = (
            mk.wrap(&key(KEK), USER, &ACCOUNT_SALT),
            mk.wrap(&key(KEK), USER, &ACCOUNT_SALT),
        );
        assert_ne!(one, two);
        assert_eq!(
            MasterKey::unwrap(&key(KEK), USER, &ACCOUNT_SALT, &two)
                .unwrap()
                .bytes(),
            mk.bytes()
        );
    }

    #[test]
    fn the_account_s_keys_and_key_check_are_as_the_vectors_say() {
        let keys = MasterKey::from_bytes(key(MK)).keys();
        assert_eq!(
            hex::encode(*keys.record),
            "140b0ce92a1685129944bfc4a53e71d40642c7636a96bb98c781c4bf99c4a9c9"
        );
        assert_eq!(
            hex::encode(*keys.index),
            "afb7cf651c81c88d2afa5e6b476972360a43e537b85323895a8f1223f6c1e641"
        );
        assert_eq!(
            hex::encode(*keys.file),
            "7c550a82db2eb6396d90f3f7bacf46f016215031e687667f1990afc3d133cb16"
        );
        assert_eq!(hex::encode(keys.check), "6066f9f70063d7170c198ea68b5fc24d");
        assert_ne!(MasterKey::random().keys().check, keys.check);
        assert_eq!(
            link_id(&keys.index, "media", &"a".repeat(64)),
            "acc9af79b6d3271747ace44c73cbda79adedd27a09db3599e33746dfd5834c79"
        );
        assert_ne!(
            link_id(&keys.index, "manifest", &"a".repeat(64)),
            link_id(&keys.index, "media", &"a".repeat(64))
        );
    }

    #[test]
    fn a_record_opens_as_the_vector_says_and_not_once_altered_moved_or_cut() {
        let keys = MasterKey::from_bytes(key(MK)).keys();
        let associated = event_associated("test-event-id");
        let record = h(EVENT_RECORD);
        assert_eq!(record.len(), 24 + 256 + 16);
        assert_eq!(
            record_open(&keys.record, &associated, &record)
                .unwrap()
                .as_slice(),
            b"\x01{\"test\":\"record\"}"
        );
        for at in [0, 23, 24, 100, record.len() - 1] {
            let mut tampered = record.clone();
            tampered[at] ^= 1;
            assert!(
                record_open(&keys.record, &associated, &tampered).is_err(),
                "byte {at} altered"
            );
        }
        assert!(
            record_open(&keys.record, &event_associated("test-event-other"), &record).is_err(),
            "under another id"
        );
        assert!(
            record_open(&keys.record, &link_associated("test-event-id"), &record).is_err(),
            "as a link"
        );
        for len in [0, 10, 24, 39, 40, record.len() - 16, record.len() - 1] {
            assert!(
                record_open(&keys.record, &associated, &record[..len]).is_err(),
                "cut to {len}"
            );
        }
        assert!(
            record_open(&keys.index, &associated, &record).is_err(),
            "another key"
        );
    }

    #[test]
    fn records_are_padded_to_whole_blocks_and_always_by_at_least_one_byte() {
        let key = key(MK);
        for (len, padded) in [
            (0, 256),
            (1, 256),
            (255, 256),
            (256, 512),
            (257, 512),
            (511, 512),
            (512, 768),
        ] {
            let plaintext: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let sealed = record_seal(&key, b"test", &plaintext);
            assert_eq!(sealed.len(), 24 + padded + 16, "{len} bytes");
            assert_eq!(
                record_open(&key, b"test", &sealed).unwrap().as_slice(),
                plaintext.as_slice()
            );
        }
        // Plaintexts ending in zeros or in 0x80 keep them.
        for plaintext in [vec![0u8; 3], vec![0x80], vec![1, 0x80, 0]] {
            let sealed = record_seal(&key, b"test", &plaintext);
            assert_eq!(*record_open(&key, b"test", &sealed).unwrap(), plaintext);
        }
        // Padding not as `record_seal` makes it is refused even when it opens: none, a short block, too much.
        for padded in [
            vec![1u8; 256],
            vec![0u8; 256],
            [vec![1u8], vec![0x80], vec![0; 254]].concat()[..200].to_vec(),
            [vec![0x80], vec![0; 511]].concat(),
        ] {
            let sealed = seal_random_nonce(&key, b"test", &padded);
            assert!(
                record_open(&key, b"test", &sealed).is_err(),
                "{} bytes",
                padded.len()
            );
        }
        // A random nonce each time.
        assert_ne!(
            record_seal(&key, b"test", b"same"),
            record_seal(&key, b"test", b"same")
        );
    }

    #[test]
    fn a_media_file_seals_alike_wherever_it_is_sealed_and_a_bit_changed_seals_unrelated() {
        let media = b"test media bytes".to_vec();
        let key_media = blob_key_media(&media);
        assert_eq!(
            hex::encode(*key_media),
            "871c2ba6a71ea24715435ce636b708a553ce817d52a5f5a5d2cf64291f89bcf6"
        );
        let sealed = blob_seal(&key_media, media.clone());
        assert_eq!(
            hex::encode(&sealed),
            "ef4fbc72bad9a8efe61e9230354a6c7bc586d99be57431de700811752f398305"
        );
        assert_eq!(
            blob_id(&sealed),
            "427a4718c903fdecbb75365e7eed2a81eb5fd70dcaab588e1252787c7a7e3687"
        );
        assert_eq!(
            blob_seal(&blob_key_media(&media), media.clone()),
            sealed,
            "deterministic"
        );
        assert_eq!(blob_open(&key_media, sealed.clone()).unwrap(), media);
        let mut changed = media.clone();
        changed[0] ^= 1;
        let key_changed = blob_key_media(&changed);
        let sealed_changed = blob_seal(&key_changed, changed);
        assert_ne!(*key_changed, *key_media);
        assert!(
            sealed_changed
                .iter()
                .zip(&sealed)
                .filter(|(a, b)| a == b)
                .count()
                < 4,
            "unrelated"
        );
        assert_ne!(blob_id(&sealed_changed), blob_id(&sealed));
        assert!(
            blob_open(&key_changed, sealed.clone()).is_err(),
            "another file's key"
        );
        let mut tampered = sealed;
        tampered[0] ^= 1;
        assert!(blob_open(&key_media, tampered).is_err());
        assert!(
            blob_id_valid(&blob_id(b"")) && !blob_id_valid(&"A".repeat(64)) && !blob_id_valid("ab")
        );
    }

    #[test]
    fn a_snapshot_seals_per_user() {
        let snapshot = b"test snapshot bytes".to_vec();
        let file_key = MasterKey::from_bytes(key(MK)).keys().file;
        let key_one = blob_key_personal(&file_key, &snapshot);
        assert_eq!(
            hex::encode(*key_one),
            "00fbb6195c732c832395c13953c578a953156cd1e1cee66c3c52d140716e0712"
        );
        let sealed = blob_seal(&key_one, snapshot.clone());
        assert_eq!(
            hex::encode(&sealed),
            "c0286859b452fc054f2965db014f6e2cbd1c07a3be330d991579cfc201d752cd3c1c3f"
        );
        let other = blob_key_personal(&MasterKey::random().keys().file, &snapshot);
        assert_ne!(*other, *key_one);
        assert_ne!(
            blob_id(&blob_seal(&other, snapshot)),
            blob_id(&sealed),
            "another user's blob"
        );
    }

    #[test]
    fn an_unknown_name_s_salt_is_stable_and_shaped_as_a_real_one() {
        let secret: [u8; 32] = std::array::from_fn(|i| i as u8);
        assert_eq!(
            hex::encode(salt_fake(&secret, USER)),
            "a74f47608b27b125d5e440c0f058335e"
        );
        assert_eq!(salt_fake(&secret, USER), salt_fake(&secret, USER));
        assert_ne!(salt_fake(&secret, USER), salt_fake(&secret, "test-other"));
        assert_eq!(salt_fake(&secret, USER).len(), account_salt_random().len());
        assert_ne!(account_salt_random(), account_salt_random());
    }

    #[test]
    fn bytes_compare_by_content() {
        assert!(bytes_equal_constant_time(b"abc", b"abc"));
        assert!(!bytes_equal_constant_time(b"abc", b"abd"));
        assert!(!bytes_equal_constant_time(b"abc", b"ab"));
        assert!(
            !bytes_equal_constant_time(b"ab", b"abc"),
            "a start of the other"
        );
        assert!(!bytes_equal_constant_time(b"", b"a"));
        assert!(bytes_equal_constant_time(b"", b""));
    }
}
