//! SQLCipher-4 compatible file encryption (AES-256-CBC, PBKDF2-HMAC-SHA512, HMAC-SHA512 per page).
use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use sha2::Sha512;

type Dec = cbc::Decryptor<aes::Aes256>;
type Enc = cbc::Encryptor<aes::Aes256>;

pub const PAGE: usize = 4096;
const RESERVE: usize = 80; // 16 IV + 64 HMAC
const MAGIC: &[u8; 16] = b"SQLite format 3\0";
const KDF_ITER: u32 = 256_000;

#[derive(zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct Keys {
    pub salt: [u8; 16],
    pub key: [u8; 32],
    pub mac_key: [u8; 32],
}

pub fn is_plain_sqlite(data: &[u8]) -> bool {
    data.len() >= 16 && &data[..16] == MAGIC
}

fn derive(password: &str, salt: [u8; 16]) -> Keys {
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(password.as_bytes(), &salt, KDF_ITER, &mut key);
    let mut msalt = salt;
    for b in msalt.iter_mut() {
        *b ^= 0x3a;
    }
    let mut mac_key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(&key, &msalt, 2, &mut mac_key);
    Keys { salt, key, mac_key }
}

pub fn new_keys(password: &str) -> Result<Keys, String> {
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt).map_err(|e| format!("Secure randomness unavailable: {e}"))?;
    Ok(derive(password, salt))
}

fn page_mac(keys: &Keys, page: &[u8], start: usize, pgno: u32) -> Vec<u8> {
    let mut m = <Hmac<Sha512> as Mac>::new_from_slice(&keys.mac_key).unwrap();
    m.update(&page[start..PAGE - RESERVE + 16]);
    m.update(&pgno.to_le_bytes());
    m.finalize().into_bytes().to_vec()
}

/// Decrypt a whole file, rejecting unsupported formats and unauthenticated pages.
pub fn decrypt(data: &[u8], password: &str) -> Result<(Vec<u8>, Keys), String> {
    if data.len() < PAGE || data.len() % PAGE != 0 {
        return Err("This file is not a supported encrypted SQLite database.".into());
    }
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&data[..16]);
    let keys = derive(password, salt);
    let mut out = Vec::with_capacity(data.len());
    for (i, chunk) in data.chunks(PAGE).enumerate() {
        let start = if i == 0 { 16 } else { 0 };
        let mut verifier = <Hmac<Sha512> as Mac>::new_from_slice(&keys.mac_key).unwrap();
        verifier.update(&chunk[start..PAGE - RESERVE + 16]);
        verifier.update(&(i as u32 + 1).to_le_bytes());
        if verifier.verify_slice(&chunk[PAGE - 64..]).is_err() {
            // page 1 also tells a wrong password apart from damage: every later page was written with the right key
            return Err(if i == 0 { "Wrong password (or unsupported encryption format).".into() } else { format!("The file is damaged: page {} failed its integrity check.", i + 1) });
        }
        let iv = &chunk[PAGE - RESERVE..PAGE - RESERVE + 16];
        let mut buf = chunk[start..PAGE - RESERVE].to_vec();
        Dec::new(&keys.key.into(), iv.into())
            .decrypt_padded_mut::<NoPadding>(&mut buf)
            .map_err(|_| "decrypt failed".to_string())?;
        if i == 0 {
            out.extend_from_slice(MAGIC);
        }
        out.extend_from_slice(&buf);
        out.extend_from_slice(&[0u8; RESERVE]);
    }
    check_complete(&out, data.len())?;
    Ok((out, keys))
}

/// Encrypt plain SQLite bytes (page size must be 4096 with 80 reserved bytes, as we always create them).
pub fn encrypt(plain: &[u8], keys: &Keys) -> Result<Vec<u8>, String> {
    if plain.len() < PAGE || plain.len() % PAGE != 0 || plain[16..18] != [0x10, 0x00] || plain[20] != RESERVE as u8 {
        return Err(format!("Cannot encrypt: expected 4096-byte pages and 80 reserved bytes (found reserved={}). Original file is unchanged.", plain.get(20).copied().unwrap_or(0)));
    }
    let mut out = Vec::with_capacity(plain.len());
    for (i, chunk) in plain.chunks(PAGE).enumerate() {
        let start = if i == 0 { 16 } else { 0 };
        let mut iv = [0u8; 16];
        getrandom::getrandom(&mut iv).map_err(|e| format!("Secure randomness unavailable: {e}"))?;
        let mut buf = chunk[start..PAGE - RESERVE].to_vec();
        let len = buf.len();
        Enc::new(&keys.key.into(), &iv.into())
            .encrypt_padded_mut::<NoPadding>(&mut buf, len)
            .map_err(|_| "encrypt failed".to_string())?;
        let mut page = vec![0u8; PAGE];
        if i == 0 {
            page[..16].copy_from_slice(&keys.salt);
        }
        page[start..PAGE - RESERVE].copy_from_slice(&buf);
        page[PAGE - RESERVE..PAGE - RESERVE + 16].copy_from_slice(&iv);
        let mac = page_mac(keys, &page, start, i as u32 + 1);
        page[PAGE - 64..].copy_from_slice(&mac);
        out.extend_from_slice(&page);
    }
    Ok(out)
}

/// The decrypted header says how many pages the database has (offset 28, valid when the change counter at
/// offset 24 equals the "version-valid-for" number at offset 92). A shorter file was cut off.
pub fn check_complete(plain: &[u8], file_len: usize) -> Result<(), String> {
    if plain.len() < 96 { return Ok(()); }
    let be = |o: usize| u32::from_be_bytes([plain[o], plain[o + 1], plain[o + 2], plain[o + 3]]);
    let pages = be(28) as usize;
    if pages > 0 && be(24) == be(92) && pages > file_len / PAGE {
        return Err("The file looks incomplete or damaged: it is shorter than its header says.".into());
    }
    Ok(())
}

/// Memory the person can still use, in MB, when the system can tell (the smaller of free RAM and free address space).
pub fn free_memory_mb() -> Option<u64> {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Ms { len: u32, load: u32, total_phys: u64, avail_phys: u64, total_page: u64, avail_page: u64, total_virt: u64, avail_virt: u64, avail_ext: u64 }
        #[link(name = "kernel32")]
        unsafe extern "system" { fn GlobalMemoryStatusEx(b: *mut Ms) -> i32; }
        let mut m = Ms { len: std::mem::size_of::<Ms>() as u32, load: 0, total_phys: 0, avail_phys: 0, total_page: 0, avail_page: 0, total_virt: 0, avail_virt: 0, avail_ext: 0 };
        // SAFETY: the struct has the layout of MEMORYSTATUSEX and its length field is set
        if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 { return None; }
        return Some(m.avail_phys.min(m.avail_virt) / 1_048_576);
    }
    #[cfg(target_os = "linux")]
    {
        let t = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kb: u64 = t.lines().find(|l| l.starts_with("MemAvailable:"))?.split_whitespace().nth(1)?.parse().ok()?;
        return Some(kb / 1024);
    }
    #[allow(unreachable_code)]
    None
}

/// Opening an encrypted file keeps the encrypted bytes, the decrypted copy and the working copy in memory at
/// once, so ask for about three times the file size.
pub fn memory_needed_mb(file_len: u64) -> u64 { (file_len * 3).div_ceil(1_048_576) }

/// Checks done before an encrypted file is read: Err("LARGE:<needed MB>:<file MB>") asks the person to confirm,
/// another Err is a refusal because there is clearly not enough free memory.
pub fn check_size(file_len: u64, warn_mb: u64, confirmed: bool) -> Result<(), String> {
    let need = memory_needed_mb(file_len);
    if let Some(free) = free_memory_mb() {
        if need > free {
            return Err(format!("This encrypted file is too large to open here: encrypted files are loaded into memory and it needs about {need} MB, but only about {free} MB is free."));
        }
    }
    if !confirmed && file_len > warn_mb * 1_048_576 {
        return Err(format!("LARGE:{need}:{}", file_len.div_ceil(1_048_576)));
    }
    Ok(())
}
