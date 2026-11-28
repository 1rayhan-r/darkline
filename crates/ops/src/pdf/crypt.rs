//! Encryption of written objects with the standard security handler: AES-256 (revision 6),
//! AES-128 (revision 4) and RC4-128 (revision 3). Strings and streams are encrypted one object
//! at a time as they are written.

use super::obj::{Dict, Obj};
use aes::cipher::{Array, BlockCipherEncrypt, KeyInit};
use md5::Md5;
use reader_core::{Error, ErrorKind, Result};
use sha2::{Digest, Sha256, Sha384, Sha512};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// AES-256 (PDF 2.0, revision 6). The default.
    Aes256,
    /// AES-128 (PDF 1.6, revision 4).
    Aes128,
    /// RC4 128-bit (PDF 1.4, revision 3), for very old readers only.
    Rc4,
}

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

const PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9,
    0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// How a save keeps `src` encrypted as it was (none when it isn't): AES-256 with the same user
/// password (the one it was opened with, or none when it opens without one) and the same
/// permissions; the owner password when it was opened with that, else a random one nobody knows,
/// so the restrictions can't be lifted either.
pub fn kept(src: &super::Source) -> Option<EncryptOptions> {
    if !src.trailer.encrypted {
        return None;
    }
    let pw = src.password().unwrap_or("").to_string();
    let open = src.opens_without_password();
    let user = if open { String::new() } else { pw.clone() };
    let owner = if !pw.is_empty() {
        pw
    } else {
        let mut b = [0u8; 16];
        random(&mut b).ok()?;
        b.iter().map(|x| format!("{x:02x}")).collect()
    };
    // Unknown permissions: as the app's own encryption does, everything allowed.
    let p = src.trailer.permissions.unwrap_or(-1) as u32;
    let on = |bit: u32| p & (1 << bit) != 0;
    Some(EncryptOptions {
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
    })
}

pub fn random(buf: &mut [u8]) -> Result<()> {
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

/// AES-CBC with a random IV in front and PKCS#7 padding: how PDF encrypts AES strings and streams.
fn aes_encrypt(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut iv = [0u8; 16];
    let _ = random(&mut iv);
    let pad = 16 - data.len() % 16;
    let mut out = Vec::with_capacity(16 + data.len() + pad);
    out.extend_from_slice(&iv);
    out.extend_from_slice(data);
    out.extend(std::iter::repeat_n(pad as u8, pad));
    cbc(key, &iv, &mut out[16..]);
    out
}

/// Revision 6 password hash (ISO 32000-2, algorithm 2.B).
fn hash_r6(pw: &[u8], salt: &[u8], udata: &[u8]) -> Vec<u8> {
    let mut k: Vec<u8> = Sha256::digest([pw, salt, udata].concat()).to_vec();
    let mut round = 0u32;
    loop {
        let mut k1 = Vec::with_capacity(64 * (pw.len() + k.len() + udata.len()));
        for _ in 0..64 {
            k1.extend_from_slice(pw);
            k1.extend_from_slice(&k);
            k1.extend_from_slice(udata);
        }
        let iv: [u8; 16] = k[16..32].try_into().unwrap();
        cbc(&k[..16], &iv, &mut k1);
        let e = k1;
        let m = e[..16].iter().map(|&b| b as u32).sum::<u32>() % 3;
        k = match m {
            0 => Sha256::digest(&e).to_vec(),
            1 => Sha384::digest(&e).to_vec(),
            _ => Sha512::digest(&e).to_vec(),
        };
        round += 1;
        if round >= 64 && (*e.last().unwrap() as u32) <= round - 32 {
            break;
        }
    }
    k.truncate(32);
    k
}

fn padded(pw: &str) -> Vec<u8> {
    let b = pw.as_bytes();
    let mut v: Vec<u8> = b.iter().copied().take(32).collect();
    v.extend_from_slice(&PAD[..32 - v.len()]);
    v
}

/// Encrypts the strings and streams of objects as they are written.
pub struct Encryptor {
    method: Method,
    key: Vec<u8>,
    dict: Dict,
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
        let key;
        match o.method {
            Method::Aes256 => {
                let mut fk = [0u8; 32];
                let mut salts = [0u8; 32];
                random(&mut fk)?;
                random(&mut salts)?;
                let trunc = |s: &str| s.as_bytes()[..s.len().min(127)].to_vec();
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
                let c = aes::Aes256::new(&Array::from(fk));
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
                key = fk.to_vec();
            }
            Method::Aes128 | Method::Rc4 => {
                let rev = if o.method == Method::Aes128 { 4 } else { 3 };
                // O (algorithm 3).
                let mut h = Md5::digest(padded(if o.owner_password.is_empty() { &o.user_password } else { &o.owner_password })).to_vec();
                for _ in 0..50 {
                    h = Md5::digest(&h).to_vec();
                }
                let mut ov = padded(&o.user_password);
                for i in 0..20u8 {
                    let k: Vec<u8> = h.iter().map(|b| b ^ i).collect();
                    rc4(&k, &mut ov);
                }
                // The file key (algorithm 2).
                let mut m = Md5::new();
                m.update(padded(&o.user_password));
                m.update(&ov);
                m.update((p as i32).to_le_bytes());
                m.update(id0);
                if rev == 4 && !o.encrypt_metadata {
                    m.update([0xFF; 4]);
                }
                let mut fk = m.finalize().to_vec();
                for _ in 0..50 {
                    fk = Md5::digest(&fk).to_vec();
                }
                // U (algorithm 5).
                let mut u = Md5::digest([PAD.as_slice(), id0].concat()).to_vec();
                for i in 0..20u8 {
                    let k: Vec<u8> = fk.iter().map(|b| b ^ i).collect();
                    rc4(&k, &mut u);
                }
                u.extend_from_slice(&[0u8; 16]);
                d.set("O", Obj::Str(ov));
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
        Ok(Encryptor { method: o.method, key, dict: d })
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

    fn object_key(&self, num: u32, gn: u16) -> Vec<u8> {
        let mut m = Md5::new();
        m.update(&self.key);
        m.update(&num.to_le_bytes()[..3]);
        m.update(gn.to_le_bytes());
        if self.method == Method::Aes128 {
            m.update(b"sAlT");
        }
        let k = m.finalize();
        k[..(self.key.len() + 5).min(16)].to_vec()
    }

    /// Encrypt a string or stream of object `num gn`.
    pub fn encrypt(&self, num: u32, gn: u16, data: &[u8]) -> Vec<u8> {
        match self.method {
            Method::Aes256 => aes_encrypt(&self.key, data),
            Method::Aes128 => aes_encrypt(&self.object_key(num, gn), data),
            Method::Rc4 => {
                let mut v = data.to_vec();
                rc4(&self.object_key(num, gn), &mut v);
                v
            }
        }
    }
}
