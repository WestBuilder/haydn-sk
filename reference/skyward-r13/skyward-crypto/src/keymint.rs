use crate::token::Token;
use anyhow::{bail, ensure, Context, Result};
use skyward_binder::driver::{Binder, Handle};
use skyward_binder::hidl::{self, Answer, Message};
use skyward_binder::parcel::Parcel;
use skyward_binder::{service, status};

/// The phone's own key service, the only thing that can use a key the
/// hardware wrapped. Phones newer than the KeyMint interface answer here.
pub const SERVICE: &str = "android.hardware.security.keymint.IKeyMintDevice/default";

const DEVICE: &str = "android.hardware.security.keymint.IKeyMintDevice";
const OPERATION: &str = "android.hardware.security.keymint.IKeyMintOperation";

const GET_HARDWARE_INFO: u32 = 1;
const UPGRADE_KEY: u32 = 6;
const CONVERT_STORAGE_KEY: u32 = 13;
const GET_KEY_CHARACTERISTICS: u32 = 14;
const BEGIN: u32 = 10;

/// The older interface, which phones built before KeyMint answer on.
const HIDL_41: &str = "android.hardware.keymaster@4.1::IKeymasterDevice";
const HIDL_40: &str = "android.hardware.keymaster@4.0::IKeymasterDevice";

const HIDL_GET_HARDWARE_INFO: u32 = 1;
const HIDL_GET_KEY_CHARACTERISTICS: u32 = 9;
const HIDL_EXPORT_KEY: u32 = 10;
const HIDL_UPGRADE_KEY: u32 = 12;
const HIDL_BEGIN: u32 = 16;
const HIDL_UPDATE: u32 = 17;
const HIDL_FINISH: u32 = 18;
const HIDL_ABORT: u32 = 19;

/// Raw bytes, in the older interface's numbering.
const HIDL_KEY_FORMAT_RAW: u32 = 3;

/// The top of a tag says what kind of value it carries.
const TAG_KIND: i32 = -268_435_456;
const KIND_ULONG: i32 = 1_342_177_280;
const KIND_ULONG_REP: i32 = -1_610_612_736;
const KIND_DATE: i32 = 1_610_612_736;
const KIND_BYTES: i32 = -1_879_048_192;
const KIND_BIGNUM: i32 = -2_147_483_648;
const UPDATE: u32 = 2;
const FINISH: u32 = 3;
const ABORT: u32 = 4;

/// How long the nonce of an AES-GCM key is here.
const NONCE_BYTES: usize = 12;

/// The key service's way of saying the key was made under an older build of
/// the phone's own firmware and has to be renewed before it will be used.
const KEY_REQUIRES_UPGRADE: i32 = -62;

const PURPOSE_DECRYPT: i32 = 1;
const BLOCK_MODE_GCM: i32 = 32;
const PADDING_NONE: i32 = 1;

/// What a key parameter is tagged with. The high bits say which kind of
/// value follows, which is why the numbers look arbitrary.
const TAG_BLOCK_MODE: i32 = 536_870_916;
const TAG_PADDING: i32 = 536_870_918;
const TAG_MAC_LENGTH: i32 = 805_307_371;
const TAG_APPLICATION_ID: i32 = -1_879_047_591;
const TAG_NONCE: i32 = -1_879_047_191;

/// Which arm of a parameter's value is used.
const VALUE_PADDING_MODE: i32 = 3;
const VALUE_INTEGER: i32 = 11;
const VALUE_BLOB: i32 = 14;
const VALUE_BLOCK_MODE: i32 = 2;

/// The tag's value and which arm it is written as.
#[derive(Clone, Copy)]
enum Value<'a> {
    Enum(i32, i32),
    Integer(i32),
    Blob(&'a [u8]),
}

#[derive(Clone, Copy)]
struct Param<'a> {
    tag: i32,
    value: Value<'a>,
}

fn parameter(p: &mut Parcel, tag: i32, value: Value) {
    // Each parameter is a structure of its own: it says it is there, then
    // how long it is, so the far side can step over what it does not know.
    p.i32(1);
    let start = p.here();
    p.i32(0);
    p.i32(tag);
    // The value is a structure of its own too, and says so the same way,
    // though it carries no length because only one arm of it is ever set.
    p.i32(1);
    match value {
        Value::Enum(arm, v) => {
            p.i32(arm);
            p.i32(v);
        }
        Value::Integer(v) => {
            p.i32(VALUE_INTEGER);
            p.i32(v);
        }
        Value::Blob(v) => {
            p.i32(VALUE_BLOB);
            p.blob(v);
        }
    }
    let size = (p.here() - start) as i32;
    p.fill(start, size);
}

fn parameters(p: &mut Parcel, params: &[Param<'_>]) {
    p.i32(params.len() as i32);
    for param in params {
        parameter(p, param.tag, param.value);
    }
}

/// Hand over the note the secure world wrote when the user answered their
/// screen lock. A key guarded by the screen lock is refused without it.
fn vouched(p: &mut Parcel, note: &Token) {
    p.i32(1);
    let start = p.here();
    p.i32(0);
    p.i64(note.challenge);
    p.i64(note.user);
    p.i64(note.authenticator);
    p.i32(note.kind);
    // The time it was written is a structure of its own.
    p.i32(1);
    let when = p.here();
    p.i32(0);
    p.i64(note.when);
    let size = (p.here() - when) as i32;
    p.fill(when, size);
    p.blob(&note.mac);
    let size = (p.here() - start) as i32;
    p.fill(start, size);
}

/// Hold bytes for a buffer in the older layout, even when there are none,
/// so its address is a place the driver can copy from.
fn hold_bytes(message: &mut Message, bytes: &[u8]) -> u64 {
    match bytes.is_empty() {
        true => message.hold(vec![0]),
        false => message.hold(bytes.to_vec()),
    }
}

/// Write a key parameter vector in the older layout: a frame, the array of
/// fixed-size entries, and one address for each entry's bytes.
fn hidl_parameters(message: &mut Message, params: &[Param<'_>]) {
    let mut blobs = Vec::with_capacity(params.len());
    for param in params {
        let addressed = match param.value {
            Value::Blob(bytes) => (hold_bytes(message, bytes), bytes.len()),
            _ => (hold_bytes(message, &[]), 0),
        };
        blobs.push(addressed);
    }
    let count = params.len();
    let mut raw = vec![0u8; count * 32];
    for (i, param) in params.iter().enumerate() {
        let slot = &mut raw[i * 32..(i + 1) * 32];
        slot[0..4].copy_from_slice(&(param.tag as u32).to_le_bytes());
        match param.value {
            Value::Enum(_, v) | Value::Integer(v) => {
                slot[8..12].copy_from_slice(&(v as u32).to_le_bytes());
            }
            Value::Blob(_) => {
                let (at, length) = blobs[i];
                slot[16..24].copy_from_slice(&at.to_le_bytes());
                slot[24..32].copy_from_slice(&(length as u64).to_le_bytes());
            }
        }
    }
    let array_length = count * 32;
    let array_at = match raw.is_empty() {
        true => hold_bytes(message, &[]),
        false => message.hold(raw),
    };
    let mut frame = Vec::with_capacity(16);
    frame.extend_from_slice(&array_at.to_le_bytes());
    frame.extend_from_slice(&(count as u64).to_le_bytes());
    let frame_at = message.hold(frame);
    let frame_index = message.block_at(frame_at, 16, None);
    let array_index = message.block_at(array_at, array_length, Some((frame_index, 0)));
    for (i, _) in params.iter().enumerate() {
        let (at, length) = blobs[i];
        message.block_at(at, length, Some((array_index, i * 32 + 16)));
    }
}

/// Write a hardware authorization note in the older layout: the fixed
/// fields in one address, and the signature in another inside it.
fn hidl_auth_token(message: &mut Message, note: Option<&Token>) {
    let mac = note.map_or(&[][..], |note| note.mac.as_slice());
    let mac_at = hold_bytes(message, mac);
    let mut raw = vec![0u8; 56];
    if let Some(note) = note {
        raw[0..8].copy_from_slice(&(note.challenge as u64).to_le_bytes());
        raw[8..16].copy_from_slice(&(note.user as u64).to_le_bytes());
        raw[16..24].copy_from_slice(&(note.authenticator as u64).to_le_bytes());
        raw[24..28].copy_from_slice(&(note.kind as u32).to_le_bytes());
        raw[32..40].copy_from_slice(&(note.when as u64).to_le_bytes());
    }
    raw[40..48].copy_from_slice(&mac_at.to_le_bytes());
    raw[48..56].copy_from_slice(&(mac.len() as u64).to_le_bytes());
    let raw_at = message.hold(raw);
    let token_index = message.block_at(raw_at, 56, None);
    message.block_at(mac_at, mac.len(), Some((token_index, 40)));
}

/// Write an empty verification token in the older layout: the fixed fields,
/// an empty array inside them, and an empty signature.
fn hidl_verification_token(message: &mut Message) {
    let params_at = hold_bytes(message, &[]);
    let mac_at = hold_bytes(message, &[]);
    let mut raw = vec![0u8; 56];
    raw[16..24].copy_from_slice(&params_at.to_le_bytes());
    raw[40..48].copy_from_slice(&mac_at.to_le_bytes());
    let raw_at = message.hold(raw);
    let token_index = message.block_at(raw_at, 56, None);
    message.block_at(params_at, 0, Some((token_index, 16)));
    message.block_at(mac_at, 0, Some((token_index, 40)));
}

fn hidl_text(read: &mut Answer) -> Result<String> {
    let frame = read.pointed().context("read the frame of a string")?;
    ensure!(frame.len() >= 16, "a string's frame is {} bytes", frame.len());
    let count = u32::from_le_bytes(frame[8..12].try_into().expect("four bytes")) as usize;
    let data = read.pointed().context("read the bytes of a string")?;
    ensure!(data.len() >= count, "a string says {count} bytes but carries {}", data.len());
    Ok(String::from_utf8_lossy(&data[..count]).trim_end_matches('\0').to_string())
}

fn hidl_vector(read: &mut Answer) -> Result<Vec<u8>> {
    let frame = read.pointed().context("read the frame of a byte array")?;
    ensure!(frame.len() >= 16, "a byte array's frame is {} bytes", frame.len());
    let count = u32::from_le_bytes(frame[8..12].try_into().expect("four bytes")) as usize;
    let data = read.pointed().context("read a byte array")?;
    ensure!(data.len() >= count, "a byte array says {count} bytes but carries {}", data.len());
    Ok(data[..count].to_vec())
}

/// Read one fixed-size key parameter entry out of its array.
fn hidl_parameter(array: &[u8], index: usize) -> Result<(i32, i64)> {
    let start = index * 32;
    let slot = array.get(start..start + 32).context("read a key parameter out of its array")?;
    let tag = i32::from_le_bytes(slot[0..4].try_into().expect("four bytes"));
    let value = match tag & TAG_KIND {
        KIND_ULONG | KIND_ULONG_REP | KIND_DATE => i64::from_le_bytes(slot[8..16].try_into().expect("eight bytes")),
        KIND_BYTES | KIND_BIGNUM => u64::from_le_bytes(slot[24..32].try_into().expect("eight bytes")) as i64,
        _ => i32::from_le_bytes(slot[8..12].try_into().expect("four bytes")) as i64,
    };
    Ok((tag, value))
}

/// Go over a key parameter vector in a reply, consuming its addresses.
fn skip_hidl_parameters(read: &mut Answer) -> Result<()> {
    let frame = read.pointed().context("read the frame of a key parameter vector")?;
    ensure!(frame.len() >= 16, "a key parameter vector's frame is {} bytes", frame.len());
    let count = u32::from_le_bytes(frame[8..12].try_into().expect("four bytes")) as usize;
    let array = read.pointed().context("read a key parameter array")?;
    ensure!(array.len() >= count * 32, "a key parameter array says {count} entries but carries {}", array.len());
    for _ in 0..count {
        read.pointed().context("read a key parameter's bytes")?;
    }
    Ok(())
}

fn hidl_characteristics(read: &mut Answer) -> Result<Vec<(i32, i64)>> {
    let block = read.pointed().context("read the key's characteristics")?;
    ensure!(block.len() >= 32, "characteristics are {} bytes", block.len());
    let software = u32::from_le_bytes(block[8..12].try_into().expect("four bytes")) as usize;
    let hardware = u32::from_le_bytes(block[24..28].try_into().expect("four bytes")) as usize;
    let mut out = Vec::new();
    for count in [software, hardware] {
        let array = read.pointed().context("read a group of key parameters")?;
        ensure!(array.len() >= count * 32, "a group says {count} parameters but carries {}", array.len());
        for i in 0..count {
            out.push(hidl_parameter(array, i)?);
            read.pointed().context("read a key parameter's bytes")?;
        }
    }
    Ok(out)
}

fn refused(code: i32) -> anyhow::Error {
    status::Fault::Service { code, said: String::new() }.into()
}

/// What the phone says about its key hardware.
pub struct Hardware {
    pub version: i32,
    pub security_level: i32,
    pub name: String,
    pub author: String,
}

enum Device<'a> {
    Aidl(Handle<'a>),
    Hidl { service: Handle<'static> },
}

enum Open<'a> {
    Aidl(Handle<'a>),
    Hidl(u64),
}

/// The phone's key service, as this program talks to it.
pub struct KeyMint<'a> {
    device: Device<'a>,
}

impl<'a> KeyMint<'a> {
    /// Reach the running key service, or say that none is. Phones built with
    /// the newer KeyMint answer directly; older phones answer through the
    /// hardware service named KeyMaster 4.x, which takes the same requests
    /// in the older layout.
    pub fn open(binder: &'a Binder) -> Result<KeyMint<'a>> {
        if let Some(device) = service::find(binder, SERVICE)? {
            return Ok(KeyMint { device: Device::Aidl(device) });
        }
        let hardware: &'static Binder = Box::leak(Box::new(Binder::hardware().context("reach the phone's hardware services")?));
        for interface in [HIDL_41, HIDL_40] {
            if let Some(service) = hidl::find(hardware, interface, "default").with_context(|| format!("look up {interface}/default"))? {
                return Ok(KeyMint { device: Device::Hidl { service } });
            }
        }
        bail!("{SERVICE} is not running, and neither {HIDL_41} nor {HIDL_40} answers; the phone's key service has to be started first")
    }

    pub fn hardware(&self) -> Result<Hardware> {
        match &self.device {
            Device::Aidl(device) => {
                let reply = device.transact(GET_HARDWARE_INFO, &Parcel::call(DEVICE)).context("ask the key service about itself")?;
                let mut read = reply.read();
                status::ok(&mut read).context("ask the key service about itself")?;
                let end = read.structure()?;
                let info = Hardware {
                    version: read.i32()?,
                    security_level: read.i32()?,
                    name: read.string()?,
                    author: read.string()?,
                };
                read.go(end)?;
                Ok(info)
            }
            Device::Hidl { service, .. } => {
                let call = Message::call(HIDL_40);
                let reply = service.transact(HIDL_GET_HARDWARE_INFO, &call).context("ask the key service about itself")?;
                let mut read = Answer::new(reply.bytes());
                read.status().context("ask the key service about itself")?;
                let security_level = read.u32().context("read how well protected the key hardware is")? as i32;
                let name = hidl_text(&mut read).context("read what the key service is called")?;
                let author = hidl_text(&mut read).context("read who made the key service")?;
                Ok(Hardware {
                    version: 4,
                    security_level,
                    name,
                    author,
                })
            }
        }
    }

    /// Turn a key that only the storage hardware can use into the form it
    /// takes for this start of the phone. The key itself never leaves the
    /// secure world: what comes back is wrapped again, for the hardware to
    /// unwrap as it reads and writes.
    pub fn ephemeral_storage_key(&self, key: &[u8]) -> Result<Vec<u8>> {
        match self.convert(key) {
            Err(e) if matches!(status::refused_with(&e), Some(KEY_REQUIRES_UPGRADE) | Some(-38)) => {
                // As with a key that decrypts, the key is renewed for the
                // firmware running now, as Android's keystore2 renews one
                // for vold, and the one on disk is left as it is. A storage
                // key is bound to nothing that has to be given again.
                let renewed = self.upgrade(key, &[]).context("renew the storage key for the firmware running now")?;
                self.convert(&renewed)
            }
            converted => converted,
        }
    }

    fn convert(&self, key: &[u8]) -> Result<Vec<u8>> {
        match &self.device {
            Device::Aidl(device) => {
                let mut call = Parcel::call(DEVICE);
                call.blob(key);
                let reply = device.transact(CONVERT_STORAGE_KEY, &call).context("make a storage key for this start")?;
                let mut read = reply.read();
                status::ok(&mut read).context("make a storage key for this start")?;
                read.blob().context("read the storage key")
            }
            Device::Hidl { service, .. } => {
                let mut call = Message::call(HIDL_40);
                call.u32(HIDL_KEY_FORMAT_RAW);
                call.bytes(key);
                call.bytes(&[]);
                call.bytes(&[]);
                let reply = service.transact(HIDL_EXPORT_KEY, &call).context("make a storage key for this start")?;
                let mut read = Answer::new(reply.bytes());
                read.status().context("make a storage key for this start")?;
                let error = read.i32().context("read whether the storage key was made")?;
                if error != 0 {
                    return Err(refused(error));
                }
                hidl_vector(&mut read).context("read the storage key")
            }
        }
    }

    /// What the key service says a key may be used for: each entry is a tag
    /// and the number or length that came with it.
    pub fn authorizations(&self, key_blob: &[u8], app_id: &[u8]) -> Result<Vec<(i32, i64)>> {
        match &self.device {
            Device::Aidl(device) => {
                let mut call = Parcel::call(DEVICE);
                call.blob(key_blob);
                call.blob(app_id);
                call.blob(&[]);
                let reply = device.transact(GET_KEY_CHARACTERISTICS, &call).context("ask what the key may be used for")?;
                let mut read = reply.read();
                status::ok(&mut read).context("ask what the key may be used for")?;
                let mut out = Vec::new();
                for _ in 0..read.i32()?.max(0) {
                    let end = read.structure()?;
                    read.i32().context("read which part of the phone holds the key")?;
                    for _ in 0..read.i32()?.max(0) {
                        let next = read.structure()?;
                        let tag = read.i32()?;
                        read.i32().context("read whether the tag has a value")?;
                        read.i32().context("read which arm of the value is set")?;
                        let value = match tag & TAG_KIND {
                            KIND_ULONG | KIND_ULONG_REP | KIND_DATE => read.i64()?,
                            KIND_BYTES | KIND_BIGNUM => read.blob()?.len() as i64,
                            _ => read.i32()? as i64,
                        };
                        out.push((tag, value));
                        read.go(next)?;
                    }
                    read.go(end)?;
                }
                Ok(out)
            }
            Device::Hidl { service, .. } => {
                let mut call = Message::call(HIDL_40);
                call.bytes(key_blob);
                call.bytes(app_id);
                call.bytes(&[]);
                let reply = service.transact(HIDL_GET_KEY_CHARACTERISTICS, &call).context("ask what the key may be used for")?;
                let mut read = Answer::new(reply.bytes());
                read.status().context("ask what the key may be used for")?;
                let error = read.i32().context("read whether the key's characteristics were given")?;
                if error != 0 {
                    return Err(refused(error));
                }
                hidl_characteristics(&mut read)
            }
        }
    }

    /// Undo an AES-GCM encryption the key service did with `key_blob`. The
    /// service only hands back the plaintext when `app_id` is the one the
    /// key was made for, so a wrong secret fails here rather than yielding
    /// something that looks like a key. A key guarded by a screen lock
    /// takes the note the secure world wrote when it was answered.
    pub fn gcm_decrypt(&self, key_blob: &[u8], app_id: &[u8], nonce: &[u8], body: &[u8], note: Option<&Token>) -> Result<Vec<u8>> {
        let operation = match self.begin(PURPOSE_DECRYPT, key_blob, app_id, nonce, note) {
            Ok(operation) => operation,
            Err(e) if status::refused_with(&e) == Some(KEY_REQUIRES_UPGRADE) => {
                // The phone's firmware has moved on since this key was
                // made. Renewing it gives a key for the firmware running
                // now; the one on disk is left as it is, so nothing of the
                // phone's own is changed by reading it here.
                let renewed = self
                    .upgrade(key_blob, &upgrade_parameters(app_id))
                    .context("renew the key for the firmware running now")?;
                self.begin(PURPOSE_DECRYPT, &renewed, app_id, nonce, note).context("start a decryption with the renewed key")?
            }
            Err(e) => return Err(e),
        };
        let mut out = self.update(&operation, body)?;
        out.extend_from_slice(&self.finish(&operation)?);
        Ok(out)
    }

    /// Open a decryption with the key service and keep hold of it.
    fn begin(&self, purpose: i32, key_blob: &[u8], app_id: &[u8], nonce: &[u8], note: Option<&Token>) -> Result<Open<'a>> {
        let params = gcm_parameters(app_id, nonce);
        match &self.device {
            Device::Aidl(device) => {
                let mut call = Parcel::call(DEVICE);
                call.i32(purpose);
                call.blob(key_blob);
                parameters(&mut call, &params);
                // A key guarded by the screen lock takes the note the secure
                // world wrote when the user answered it; one that is not
                // guarded takes nothing, and is refused nothing for carrying
                // a note either.
                match note {
                    Some(note) => vouched(&mut call, note),
                    None => call.none(),
                }

                // The decryption the service opens outlives the reply that
                // named it, so take a share of it before the reply's room
                // goes back.
                let reply = device.transact(BEGIN, &call).context("start a decryption")?;
                let mut read = reply.read();
                status::ok(&mut read).context("start a decryption")?;
                read.structure().context("read what the key service answered")?;
                read.i64().context("read the decryption's challenge")?;
                let params = read.i32().context("read how many parameters the decryption came back with")?;
                for _ in 0..params.max(0) {
                    let end = read.structure().context("read a parameter the decryption came back with")?;
                    read.go(end)?;
                }
                match read.object().context("read the decryption the key service opened")? {
                    Some(h) => Ok(Open::Aidl(Handle::hold(reply.binder(), h)?)),
                    None => bail!("the key service opened no decryption"),
                }
            }
            Device::Hidl { service, .. } => {
                let mut call = Message::call(HIDL_40);
                call.u32(purpose as u32);
                call.bytes(key_blob);
                hidl_parameters(&mut call, &params);
                hidl_auth_token(&mut call, note);
                let reply = service.transact(HIDL_BEGIN, &call).context("start a decryption")?;
                let mut read = Answer::new(reply.bytes());
                read.status().context("start a decryption")?;
                let error = read.i32().context("read whether the decryption started")?;
                if error != 0 {
                    return Err(refused(error));
                }
                skip_hidl_parameters(&mut read)?;
                let handle = read.u64().context("read the decryption the key service opened")?;
                Ok(Open::Hidl(handle))
            }
        }
    }

    /// A key for the firmware running now, from one made under an older
    /// build. What it is bound to has to be given again, as `params` write
    /// it, or the service cannot tell it is the right key.
    fn upgrade(&self, key_blob: &[u8], params: &[Param<'_>]) -> Result<Vec<u8>> {
        match &self.device {
            Device::Aidl(device) => {
                let mut call = Parcel::call(DEVICE);
                call.blob(key_blob);
                parameters(&mut call, params);
                let reply = device.transact(UPGRADE_KEY, &call).context("renew the key")?;
                let mut read = reply.read();
                status::ok(&mut read).context("renew the key")?;
                read.blob().context("read the renewed key")
            }
            Device::Hidl { service, .. } => {
                let mut call = Message::call(HIDL_40);
                call.bytes(key_blob);
                hidl_parameters(&mut call, params);
                let reply = service.transact(HIDL_UPGRADE_KEY, &call).context("renew the key")?;
                let mut read = Answer::new(reply.bytes());
                read.status().context("renew the key")?;
                let error = read.i32().context("read whether the key was renewed")?;
                if error != 0 {
                    return Err(refused(error));
                }
                hidl_vector(&mut read).context("read the renewed key")
            }
        }
    }

    fn update(&self, operation: &Open<'a>, input: &[u8]) -> Result<Vec<u8>> {
        match (operation, &self.device) {
            (Open::Aidl(operation), _) => {
                let mut call = Parcel::call(OPERATION);
                call.blob(input);
                call.none();
                call.none();
                let reply = operation.transact(UPDATE, &call).context("feed the decryption")?;
                let mut read = reply.read();
                status::ok(&mut read).context("feed the decryption")?;
                read.blob().context("read what the decryption gave back")
            }
            (Open::Hidl(handle), Device::Hidl { service, .. }) => {
                let mut call = Message::call(HIDL_40);
                call.u64(*handle);
                hidl_parameters(&mut call, &[]);
                call.bytes(input);
                hidl_auth_token(&mut call, None);
                hidl_verification_token(&mut call);
                let reply = service.transact(HIDL_UPDATE, &call).context("feed the decryption")?;
                let mut read = Answer::new(reply.bytes());
                read.status().context("feed the decryption")?;
                let error = read.i32().context("read whether the decryption took the input")?;
                if error != 0 {
                    return Err(refused(error));
                }
                read.i32().context("read how much input the decryption took")?;
                skip_hidl_parameters(&mut read)?;
                hidl_vector(&mut read).context("read what the decryption gave back")
            }
            _ => bail!("the decryption belongs to another key service"),
        }
    }

    fn finish(&self, operation: &Open<'a>) -> Result<Vec<u8>> {
        match (operation, &self.device) {
            (Open::Aidl(operation), _) => {
                let mut call = Parcel::call(OPERATION);
                call.opt_blob(None);
                call.opt_blob(None);
                call.none();
                call.none();
                call.opt_blob(None);
                let reply = operation.transact(FINISH, &call).context("close the decryption")?;
                let mut read = reply.read();
                status::ok(&mut read).context("close the decryption, which is where a wrong key is refused")?;
                read.blob().context("read what the decryption ended with")
            }
            (Open::Hidl(handle), Device::Hidl { service, .. }) => {
                let mut call = Message::call(HIDL_40);
                call.u64(*handle);
                hidl_parameters(&mut call, &[]);
                call.bytes(&[]);
                call.bytes(&[]);
                hidl_auth_token(&mut call, None);
                hidl_verification_token(&mut call);
                let reply = service.transact(HIDL_FINISH, &call).context("close the decryption")?;
                let mut read = Answer::new(reply.bytes());
                read.status().context("close the decryption")?;
                let error = read.i32().context("read whether the decryption closed")?;
                if error != 0 {
                    return Err(refused(error));
                }
                skip_hidl_parameters(&mut read)?;
                hidl_vector(&mut read).context("read what the decryption ended with")
            }
            _ => bail!("the decryption belongs to another key service"),
        }
    }

    fn abort(&self, operation: &Open<'a>) -> Result<()> {
        match (operation, &self.device) {
            (Open::Aidl(operation), _) => {
                let reply = operation.transact(ABORT, &Parcel::call(OPERATION)).context("drop the decryption")?;
                status::ok(&mut reply.read()).context("drop the decryption")
            }
            (Open::Hidl(handle), Device::Hidl { service, .. }) => {
                let mut call = Message::call(HIDL_40);
                call.u64(*handle);
                let reply = service.transact(HIDL_ABORT, &call).context("drop the decryption")?;
                let mut read = Answer::new(reply.bytes());
                read.status().context("drop the decryption")?;
                let error = read.i32().context("read whether the decryption was dropped")?;
                if error != 0 {
                    return Err(refused(error));
                }
                Ok(())
            }
            _ => bail!("the decryption belongs to another key service"),
        }
    }

    /// Whether the secure world will unwrap the key at all: a decryption is
    /// opened on it under a nonce of nothing and dropped again, which reads
    /// nothing and changes nothing. It tells a key the secure world cannot
    /// unwrap, as one made under another build or bound to something not
    /// given back to it is, apart from one that merely decrypts to nothing.
    pub fn usable(&self, key_blob: &[u8], app_id: &[u8]) -> Result<()> {
        let operation = self.begin(PURPOSE_DECRYPT, key_blob, app_id, &[0; NONCE_BYTES], None)?;
        self.abort(&operation)
    }
}

/// What the key service has to be told to use an AES-GCM key: how it is
/// used, how long its tag is, what it is bound to, and the nonce it was
/// encrypted under.
///
/// What a key is bound to is named only where there is something: the
/// secure world folds the binding into the key it unwraps the key blob
/// with, and a binding to nothing named is not the same to it as none
/// named at all, so naming an empty one leaves it unable to unwrap a
/// key that was made bound to nothing.
fn upgrade_parameters<'a>(app_id: &'a [u8]) -> Vec<Param<'a>> {
    let mut params = Vec::new();
    if !app_id.is_empty() {
        params.push(Param { tag: TAG_APPLICATION_ID, value: Value::Blob(app_id) });
    }
    params
}
fn gcm_parameters<'a>(app_id: &'a [u8], nonce: &'a [u8]) -> Vec<Param<'a>> {
    let mut params = vec![
        Param { tag: TAG_BLOCK_MODE, value: Value::Enum(VALUE_BLOCK_MODE, BLOCK_MODE_GCM) },
        Param { tag: TAG_PADDING, value: Value::Enum(VALUE_PADDING_MODE, PADDING_NONE) },
        Param { tag: TAG_MAC_LENGTH, value: Value::Integer(128) },
    ];
    if !app_id.is_empty() {
        params.push(Param { tag: TAG_APPLICATION_ID, value: Value::Blob(app_id) });
    }
    params.push(Param { tag: TAG_NONCE, value: Value::Blob(nonce) });
    params
}