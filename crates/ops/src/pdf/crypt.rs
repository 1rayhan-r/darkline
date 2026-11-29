//! Encryption of written objects with the standard security handler: AES-256 (revision 6),
//! AES-128 (revision 4) and RC4-128 (revision 3). Strings and streams are encrypted one object
//! at a time as they are written.

use super::obj::{Dict, Obj};
use aes::cipher::{Array, BlockCipherEncrypt, KeyInit};
use md5::Md5;
use reader_core::{Error, ErrorKind, Result};
use sha2::{Digest, Sha256, Sha384, Sha512};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// AES-256 (PDF 2.0, revision 6). The default.
    Aes256,
    /// AES-128 (PDF 1.6, revision 4).
    Aes128,
    /// RC4 128-bit (PDF 1.4, revision 3), for very old readers only.
    Rc4,
}

/// The passwords are wiped from memory when these are dropped (as are the keys made from them).
#[derive(Clone, Debug)]
pub struct EncryptOptions {
    pub user_password: String,
    pub owner_password: String,
    pub method: Method,
    pub print: bool,
    pub print_high_quality: bool,
    pub modify: bool,
    pub copy: bool,
    pub annotate: bool,
    pub fill_forms: bool,
    pub accessibility: bool,
    pub assemble: bool,
    pub encrypt_metadata: bool,
}

impl Drop for EncryptOptions {
    fn drop(&mut self) {
        self.user_password.zeroize();
        self.owner_password.zeroize();
    }
}

const PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9,
    0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// How a save keeps `src` encrypted as it was (none when it isn't): AES-256 with the same user
/// password (the one it was opened with, or none when it opens without one) and the same
/// permissions; the owner password when it was opened with that, else a random one nobody knows,
/// so the restrictions can't be lifted either. Patched: an error when there are no random numbers
/// for that one, which fails the save; it was none, and the document was saved decrypted.
pub fn kept(src: &super::Source) -> Result<Option<EncryptOptions>> {
    if !src.trailer.encrypted {
        return Ok(None);
    }
    let pw = src.password().unwrap_or("").to_string();
    let open = src.opens_without_password();
    let user = if open { String::new() } else { pw.clone() };
    let owner = if !pw.is_empty() {
        pw
    } else {
        let mut b = [0u8; 16];
        random(&mut b)?;
        b.iter().map(|x| format!("{x:02x}")).collect()
    };
    // Unknown permissions: as the app's own encryption does, everything allowed.
    let p = src.trailer.permissions.unwrap_or(-1) as u32;
    let on = |bit: u32| p & (1 << bit) != 0;
    Ok(Some(EncryptOptions {
        user_password: user,
        owner_password: owner,
        method: Method::Aes256,
        print: on(2),
        modify: on(3),
        copy: on(4),
        annotate: on(5),
        fill_forms: on(8),
        accessibility: on(9),
        assemble: on(10),
        print_high_quality: on(11),
        encrypt_metadata: true,
    }))
}

pub fn random(buf: &mut [u8]) -> Result<()> {
    #[cfg(test)]
    if tests::FAIL_RANDOM.with(|f| f.get()) {
        return Err(Error::new(ErrorKind::Io, "no random numbers for the key: failing for a test"));
    }
    getrandom::fill(buf).map_err(|e| Error::new(ErrorKind::Io, format!("no random numbers for the key: {e}")))
}

fn rc4(key: &[u8], data: &mut [u8]) {
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    for b in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        *b ^= s[(s[i as usize].wrapping_add(s[j as usize])) as usize];
    }
}

/// AES-CBC over whole blocks (no padding) with the given 16- or 32-byte key.
fn cbc(key: &[u8], iv: &[u8; 16], data: &mut [u8]) {
    let mut prev = *iv;
    let mut run = |enc: &dyn Fn(&mut [u8; 16])| {
        for chunk in data.as_chunks_mut::<16>().0 {
            let mut b: [u8; 16] = *chunk;
            for k in 0..16 {
                b[k] ^= prev[k];
            }
            enc(&mut b);
            chunk.copy_from_slice(&b);
            prev = b;
        }
    };
    if key.len() == 32 {
        let c = aes::Aes256::new(&Array::from(<[u8; 32]>::try_from(key).unwrap()));
        run(&|b| {
            let mut a = Array::from(*b);
            c.encrypt_block(&mut a);
            b.copy_from_slice(&a);
        });
    } else {
        let c = aes::Aes128::new(&Array::from(<[u8; 16]>::try_from(&key[..16]).unwrap()));
        run(&|b| {
            let mut a = Array::from(*b);
            c.encrypt_block(&mut a);
            b.copy_from_slice(&a);
        });
    }
}

/// AES-CBC with `iv` in front and PKCS#7 padding: how PDF encrypts AES strings and streams.
fn aes_encrypt(key: &[u8], iv: [u8; 16], data: &[u8]) -> Vec<u8> {
    let pad = 16 - data.len() % 16;
    let mut out = Vec::with_capacity(16 + data.len() + pad);
    out.extend_from_slice(&iv);
    out.extend_from_slice(data);
    out.extend(std::iter::repeat_n(pad as u8, pad));
    cbc(key, &iv, &mut out[16..]);
    out
}

/// Revision 6 password hash (ISO 32000-2, algorithm 2.B).
/// Every buffer holding the password, or a key made from it, is wiped when freed.
fn hash_r6(pw: &[u8], salt: &[u8], udata: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut k = Zeroizing::new(Sha256::digest(Zeroizing::new([pw, salt, udata].concat()).as_slice()).to_vec());
    let mut round = 0u32;
    loop {
        let mut k1 = Zeroizing::new(Vec::with_capacity(64 * (pw.len() + k.len() + udata.len())));
        for _ in 0..64 {
            k1.extend_from_slice(pw);
            k1.extend_from_slice(&k);
            k1.extend_from_slice(udata);
        }
        let iv: [u8; 16] = k[16..32].try_into().unwrap();
        cbc(&k[..16], &iv, &mut k1);
        let e = k1;
        let m = e[..16].iter().map(|&b| b as u32).sum::<u32>() % 3;
        k = Zeroizing::new(match m {
            0 => Sha256::digest(e.as_slice()).to_vec(),
            1 => Sha384::digest(e.as_slice()).to_vec(),
            _ => Sha512::digest(e.as_slice()).to_vec(),
        });
        round += 1;
        if round >= 64 && (*e.last().unwrap() as u32) <= round - 32 {
            break;
        }
    }
    k.truncate(32);
    k
}

fn padded(pw: &str) -> Zeroizing<Vec<u8>> {
    let b = pw.as_bytes();
    let mut v = Zeroizing::new(Vec::with_capacity(32));
    v.extend(b.iter().copied().take(32));
    let n = v.len();
    v.extend_from_slice(&PAD[..32 - n]);
    v
}

/// Encrypts the strings and streams of objects as they are written. Its keys are wiped when it's
/// dropped.
pub struct Encryptor {
    method: Method,
    key: Zeroizing<Vec<u8>>,
    dict: Dict,
    /// AES IVs: each the next count encrypted under this random key (unpredictable, never
    /// repeated), so making the encryptor is the one step that needs random numbers, and fails
    /// without them rather than encrypt with a zero IV.
    iv_key: Zeroizing<[u8; 32]>,
    ivs: std::sync::atomic::AtomicU64,
}

impl Encryptor {
    #[allow(clippy::needless_late_init)]
    pub fn new(o: &EncryptOptions, id0: &[u8]) -> Result<Encryptor> {
        if o.owner_password.is_empty() && o.user_password.is_empty() {
            return Err(Error::new(ErrorKind::InvalidArgument, "give a user password, an owner password, or both"));
        }
        let mut p: u32 = 0xFFFF_F0C0;
        for (on, bit) in [(o.print, 2), (o.modify, 3), (o.copy, 4), (o.annotate, 5), (o.fill_forms, 8), (o.accessibility, 9), (o.assemble, 10), (o.print_high_quality, 11)] {
            if on {
                p |= 1 << bit;
            }
        }
        let mut d = Dict::new();
        d.set("Filter", Obj::name(b"Standard"));
        d.set("P", Obj::Int(p as i32 as i64));
        let mut iv_key = Zeroizing::new([0u8; 32]);
        random(iv_key.as_mut_slice())?;
        let key;
        match o.method {
            Method::Aes256 => {
                let mut fk = Zeroizing::new([0u8; 32]);
                let mut salts = [0u8; 32];
                random(fk.as_mut_slice())?;
                random(&mut salts)?;
                let trunc = |s: &str| Zeroizing::new(s.as_bytes()[..s.len().min(127)].to_vec());
                let (up, op) = (trunc(&o.user_password), trunc(&o.owner_password));
                let (uvs, uks, ovs, oks) = (&salts[0..8], &salts[8..16], &salts[16..24], &salts[24..32]);
                let u = [hash_r6(&up, uvs, &[]).as_slice(), uvs, uks].concat();
                let mut ue = fk.to_vec();
                cbc(&hash_r6(&up, uks, &[]), &[0; 16], &mut ue);
                let ov = [hash_r6(&op, ovs, &u).as_slice(), ovs, oks].concat();
                let mut oe = fk.to_vec();
                cbc(&hash_r6(&op, oks, &u), &[0; 16], &mut oe);
                let mut perms = [0u8; 16];
                perms[..4].copy_from_slice(&p.to_le_bytes());
                perms[4..8].copy_from_slice(&[0xFF; 4]);
                perms[8] = if o.encrypt_metadata { b'T' } else { b'F' };
                perms[9..12].copy_from_slice(b"adb");
                random(&mut perms[12..])?;
                let c = aes::Aes256::new(&Array::from(*fk));
                let mut a = Array::from(perms);
                c.encrypt_block(&mut a);
                d.set("V", Obj::Int(5));
                d.set("R", Obj::Int(6));
                d.set("Length", Obj::Int(256));
                d.set("O", Obj::Str(ov));
                d.set("U", Obj::Str(u));
                d.set("OE", Obj::Str(oe));
                d.set("UE", Obj::Str(ue));
                d.set("Perms", Obj::Str(a.to_vec()));
                key = Zeroizing::new(fk.to_vec());
            }
            Method::Aes128 | Method::Rc4 => {
                let rev = if o.method == Method::Aes128 { 4 } else { 3 };
                // O (algorithm 3).
                let mut h = Zeroizing::new(Md5::digest(padded(if o.owner_password.is_empty() { &o.user_password } else { &o.owner_password }).as_slice()).to_vec());
                for _ in 0..50 {
                    h = Zeroizing::new(Md5::digest(h.as_slice()).to_vec());
                }
                let mut ov = padded(&o.user_password);
                for i in 0..20u8 {
                    let k = Zeroizing::new(h.iter().map(|b| b ^ i).collect::<Vec<u8>>());
                    rc4(&k, &mut ov);
                }
                // The file key (algorithm 2).
                let mut m = Md5::new();
                m.update(padded(&o.user_password).as_slice());
                m.update(ov.as_slice());
                m.update((p as i32).to_le_bytes());
                m.update(id0);
                if rev == 4 && !o.encrypt_metadata {
                    m.update([0xFF; 4]);
                }
                let mut fk = Zeroizing::new(m.finalize().to_vec());
                for _ in 0..50 {
                    fk = Zeroizing::new(Md5::digest(fk.as_slice()).to_vec());
                }
                // U (algorithm 5).
                let mut u = Md5::digest([PAD.as_slice(), id0].concat()).to_vec();
                for i in 0..20u8 {
                    let k = Zeroizing::new(fk.iter().map(|b| b ^ i).collect::<Vec<u8>>());
                    rc4(&k, &mut u);
                }
                u.extend_from_slice(&[0u8; 16]);
                d.set("O", Obj::Str(ov.to_vec()));
                d.set("U", Obj::Str(u));
                d.set("Length", Obj::Int(128));
                if rev == 4 {
                    let mut cf = Dict::new();
                    let mut std = Dict::new();
                    std.set("CFM", Obj::name(b"AESV2"));
                    std.set("AuthEvent", Obj::name(b"DocOpen"));
                    std.set("Length", Obj::Int(16));
                    cf.set("StdCF", std);
                    d.set("V", Obj::Int(4));
                    d.set("R", Obj::Int(4));
                    d.set("CF", cf);
                    d.set("StmF", Obj::name(b"StdCF"));
                    d.set("StrF", Obj::name(b"StdCF"));
                } else {
                    d.set("V", Obj::Int(2));
                    d.set("R", Obj::Int(3));
                }
                key = fk;
            }
        }
        if o.method == Method::Aes256 {
            let mut cf = Dict::new();
            let mut std = Dict::new();
            std.set("CFM", Obj::name(b"AESV3"));
            std.set("AuthEvent", Obj::name(b"DocOpen"));
            std.set("Length", Obj::Int(32));
            cf.set("StdCF", std);
            d.set("CF", cf);
            d.set("StmF", Obj::name(b"StdCF"));
            d.set("StrF", Obj::name(b"StdCF"));
        }
        if !o.encrypt_metadata {
            d.set("EncryptMetadata", Obj::Bool(false));
        }
        Ok(Encryptor { method: o.method, key, dict: d, iv_key, ivs: std::sync::atomic::AtomicU64::new(0) })
    }

    /// The `/Encrypt` dictionary to write.
    pub fn dict(&self) -> &Dict {
        &self.dict
    }

    pub fn min_version(&self) -> &'static str {
        match self.method {
            Method::Aes256 => "2.0",
            Method::Aes128 => "1.6",
            Method::Rc4 => "1.4",
        }
    }

    fn object_key(&self, num: u32, gn: u16) -> Zeroizing<Vec<u8>> {
        let mut m = Md5::new();
        m.update(self.key.as_slice());
        m.update(&num.to_le_bytes()[..3]);
        m.update(gn.to_le_bytes());
        if self.method == Method::Aes128 {
            m.update(b"sAlT");
        }
        let mut k = m.finalize();
        let key = Zeroizing::new(k[..(self.key.len() + 5).min(16)].to_vec());
        k.as_mut_slice().zeroize();
        key
    }

    /// The next AES IV.
    fn iv(&self) -> [u8; 16] {
        let n = self.ivs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut b = Array::from([0u8; 16]);
        b[..8].copy_from_slice(&n.to_le_bytes());
        aes::Aes256::new(&Array::from(*self.iv_key)).encrypt_block(&mut b);
        b.into()
    }

    /// Encrypt a string or stream of object `num gn`.
    pub fn encrypt(&self, num: u32, gn: u16, data: &[u8]) -> Vec<u8> {
        match self.method {
            Method::Aes256 => aes_encrypt(&self.key, self.iv(), data),
            Method::Aes128 => aes_encrypt(&self.object_key(num, gn), self.iv(), data),
            Method::Rc4 => {
                let mut v = data.to_vec();
                rc4(&self.object_key(num, gn), &mut v);
                v
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// `random` fails on this thread (the system's generator failing, for M-4's tests).
        pub(crate) static FAIL_RANDOM: Cell<bool> = const { Cell::new(false) };
    }

    fn options(method: Method) -> EncryptOptions {
        EncryptOptions { user_password: "u".into(), owner_password: "o".into(), method, print: true, print_high_quality: true, modify: true, copy: true, annotate: true, fill_forms: true, accessibility: true, assemble: true, encrypt_metadata: true }
    }

    /// M-4 (security audit): with no random numbers there is no IV, and nothing is
    /// encrypted with an all-zero one instead.
    fn no_zero_iv_when_random_fails() {
        // AES-128's key comes from the passwords alone, so making the encryptor needs nothing random.
        let e = Encryptor::new(&options(Method::Aes128), &[1; 16]).unwrap();
        FAIL_RANDOM.with(|f| f.set(true));
        let out = e.encrypt(1, 0, b"secret text");
        FAIL_RANDOM.with(|f| f.set(false));
        assert_ne!(&out[..16], &[0u8; 16], "encrypted with an all-zero IV");
    }

    /// M-4: an encrypted save with no random numbers fails, rather than writing a zero IV or ID.
    fn an_encrypted_save_fails_when_random_fails() {
        let objs = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>", "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>", "<< /Length 13 >>\nstream\n(secret text)\nendstream"];
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let x = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f\r\n");
        for o in offs {
            pdf.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").as_bytes());
        let doc = crate::edit::open(std::sync::Arc::new(crate::util::Bytes::Owned(pdf)), None, None).unwrap();
        let o = crate::pdf::SaveOptions { mode: crate::pdf::SaveMode::Rewrite, encrypt: Some(options(Method::Aes128)), ..Default::default() };
        FAIL_RANDOM.with(|f| f.set(true));
        let r = doc.to_bytes(&o);
        FAIL_RANDOM.with(|f| f.set(false));
        assert!(r.is_err(), "saved encrypted without random numbers");
    }

    /// L-2 (security review): an encrypted document that opens without a password, saved as it
    /// was (`kept`, as the app, the CLI's redaction and the mobile library do), needs a random owner
    /// password; when the system's generator failed for it, `kept` was `None`, and the save wrote
    /// the document decrypted. (Failing for the whole save too, the save failed at its own.)
    fn a_kept_encryption_fails_the_save_rather_than_dropping_it() {
        let objs = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>", "<< /Type /Page /Parent 2 0 R >>"];
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let x = pdf.len();
        pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f\r\n");
        for o in offs {
            pdf.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").as_bytes());
        let open = |b: Vec<u8>| crate::edit::open(std::sync::Arc::new(crate::util::Bytes::Owned(b)), None, None).unwrap();
        let mut owner_only = options(Method::Aes256);
        owner_only.user_password = String::new();
        let o = crate::pdf::SaveOptions { mode: crate::pdf::SaveMode::Rewrite, encrypt: Some(owner_only), ..Default::default() };
        let doc = open(open(pdf).to_bytes(&o).unwrap());
        FAIL_RANDOM.with(|f| f.set(true));
        let keep = kept(doc.source(0));
        FAIL_RANDOM.with(|f| f.set(false));
        let saved = keep.and_then(|keep| doc.to_bytes(&crate::pdf::SaveOptions { encrypt: keep, ..Default::default() }));
        assert!(saved.map_or(true, |b| b.windows(8).any(|w| w == b"/Encrypt")), "saved without its encryption");
    }

    /// M-4 (security audit), L-2 (security review): nothing is encrypted with a zero IV, an encrypted save fails, and one keeping its encryption fails rather than dropping it, when there are no random numbers.
    #[test]
    fn no_zero_iv_or_id_when_random_fails() {
        let cases: &[(&str, fn())] = &[
            ("no_zero_iv_when_random_fails", no_zero_iv_when_random_fails),
            ("an_encrypted_save_fails_when_random_fails", an_encrypted_save_fails_when_random_fails),
            ("a_kept_encryption_fails_the_save_rather_than_dropping_it", a_kept_encryption_fails_the_save_rather_than_dropping_it),
        ];
        for (name, case) in cases {
            eprintln!("case: {name}");
            case();
        }
    }
}
