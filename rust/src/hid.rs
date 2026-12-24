use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
#[cfg(all(windows, not(any(test, feature = "fake"))))]
use std::sync::mpsc::channel;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const VID: u16 = 0x046D;

#[derive(Debug, Clone)]
pub enum Error {
    Offline(u8),
    Hidpp(u8, String),
    NoReply,
    Io(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Offline(_) => write!(f, "mouse asleep or off - move it to wake it"),
            Error::Hidpp(c, m) if m.is_empty() => write!(f, "device error {c}"),
            Error::Hidpp(_, m) => write!(f, "{m}"),
            Error::NoReply => write!(f, "no reply from the mouse"),
            Error::Io(m) => write!(f, "{m}"),
        }
    }
}

pub type Res<T> = Result<T, Error>;

pub fn err<T>(code: u8, msg: impl Into<String>) -> Res<T> {
    Err(Error::Hidpp(code, msg.into()))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Receiver,
    Wired,
}

pub struct Iface {
    pub pid: u16,
    pub kind: Kind,
    pub name: String,
    pub paths: Vec<(std::ffi::CString, u16)>,
}

/// Group the HID collections of one physical receiver / mouse. Windows gives every
/// collection its own path; two identical receivers share the PID.
pub fn device_key(path: &str, pid: u16) -> String {
    let p = path.to_lowercase();
    let parts: Vec<&str> = p.split('#').collect();
    if parts.len() < 4 {
        return format!("{pid:04x}|{p}");
    }
    let mut hw = parts[1].to_string();
    if let Some(i) = hw.find("&col") {
        let rest = &hw[i + 4..];
        let n = rest.chars().take_while(|c| c.is_ascii_hexdigit()).count();
        hw = format!("{}{}", &hw[..i], &rest[n..]);
    }
    let mut inst = parts[2].to_string();
    if let Some(i) = inst.rfind('&') {
        let tail = &inst[i + 1..];
        if tail.len() == 4 && tail.chars().all(|c| c.is_ascii_hexdigit()) {
            inst.truncate(i);
        }
    }
    format!("{hw}|{inst}")
}

fn receiver_name(pid: u16) -> Option<&'static str> {
    match pid {
        0xC539 | 0xC53A | 0xC53F | 0xC545 | 0xC547 | 0xC54D | 0xC541 | 0xC548 => {
            Some("LIGHTSPEED receiver")
        }
        0xC52B | 0xC532 => Some("Unifying receiver"),
        _ => None,
    }
}

#[cfg(all(windows, not(any(test, feature = "fake"))))]
pub fn enumerate() -> Res<Vec<Iface>> {
    let api = hidapi::HidApi::new().map_err(|e| Error::Io(e.to_string()))?;
    let mut out: Vec<(String, Iface)> = Vec::new();
    for d in api.device_list() {
        if d.vendor_id() != VID || !(d.usage_page() == 0xFF00 || d.usage_page() == 0xFF43) {
            continue;
        }
        let path = d.path().to_owned();
        let key = device_key(&path.to_string_lossy(), d.product_id());
        let prod = d.product_string().unwrap_or("").to_string();
        if let Some((_, i)) = out.iter_mut().find(|(k, _)| *k == key) {
            i.paths.push((path, d.usage()));
            continue;
        }
        let kind = if receiver_name(d.product_id()).is_some() || prod.to_lowercase().contains("receiver") {
            Kind::Receiver
        } else {
            Kind::Wired
        };
        let name = receiver_name(d.product_id()).map(|s| s.to_string()).unwrap_or(if prod.is_empty() {
            format!("Logitech device {:04X}", d.product_id())
        } else {
            prod
        });
        out.push((key, Iface { pid: d.product_id(), kind, name, paths: vec![(path, d.usage())] }));
    }
    Ok(out.into_iter().map(|(_, i)| i).collect())
}

#[cfg(any(test, feature = "fake"))]
pub fn enumerate() -> Res<Vec<Iface>> {
    crate::fake::enumerate()
}

#[cfg(not(any(windows, test, feature = "fake")))]
pub fn enumerate() -> Res<Vec<Iface>> {
    Err(Error::Io("this build only talks to mice on Windows".into()))
}

/// One reader thread per HID handle; the long-report handle also takes writes.
pub struct Transport {
    write_tx: Sender<Vec<u8>>,
    pub rx: Mutex<Receiver<Vec<u8>>>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    pub long_len: usize,
}

impl Transport {
    #[cfg(all(windows, not(any(test, feature = "fake"))))]
    pub fn open(iface: &Iface) -> Res<Transport> {
        let api = hidapi::HidApi::new().map_err(|e| Error::Io(e.to_string()))?;
        let (tx, rx) = channel::<Vec<u8>>();
        let (wtx, wrx) = channel::<Vec<u8>>();
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        // long reports: usage 0x0002 on page 0xFF00, 0x0602 on page 0xFF43
        let writer = iface.paths.iter().position(|(_, u)| u & 0xFF == 0x02).unwrap_or(0);
        let mut wrx = Some(wrx);
        let mut opened = 0;
        for (i, (path, _)) in iface.paths.iter().enumerate() {
            let dev = match api.open_path(path) {
                Ok(d) => d,
                Err(_) => continue,
            };
            opened += 1;
            let tx = tx.clone();
            let stop = stop.clone();
            let w = if i == writer { wrx.take() } else { None };
            threads.push(std::thread::spawn(move || {
                let mut buf = [0u8; 64];
                while !stop.load(Ordering::Relaxed) {
                    if let Some(w) = &w {
                        while let Ok(msg) = w.try_recv() {
                            let _ = dev.write(&msg);
                        }
                    }
                    match dev.read_timeout(&mut buf, 2) {
                        Ok(n) if n > 0 => {
                            let _ = tx.send(buf[..n].to_vec());
                        }
                        Ok(_) => {}
                        Err(_) => std::thread::sleep(Duration::from_millis(20)),
                    }
                }
            }));
        }
        if opened == 0 || wrx.is_some() {
            stop.store(true, Ordering::Relaxed);
            return Err(Error::Io("could not open the receiver (is G HUB holding it?)".into()));
        }
        Ok(Transport { write_tx: wtx, rx: Mutex::new(rx), stop, threads, long_len: 20 })
    }

    #[cfg(any(test, feature = "fake"))]
    pub fn open(_iface: &Iface) -> Res<Transport> {
        Ok(crate::fake::open())
    }

    #[cfg(not(any(windows, test, feature = "fake")))]
    pub fn open(_iface: &Iface) -> Res<Transport> {
        Err(Error::Io("this build only talks to mice on Windows".into()))
    }

    #[cfg(any(test, feature = "fake"))]
    pub fn from_channels(write_tx: Sender<Vec<u8>>, rx: Receiver<Vec<u8>>) -> Transport {
        Transport { write_tx, rx: Mutex::new(rx), stop: Arc::new(AtomicBool::new(false)), threads: vec![], long_len: 20 }
    }

    pub fn write(&self, msg: Vec<u8>) -> Res<()> {
        self.write_tx.send(msg).map_err(|_| Error::Io("receiver closed".into()))
    }

    pub fn close(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.close();
    }
}

/// HID++ 2.0 on one device number of a transport.
pub struct Hidpp {
    pub t: Arc<Transport>,
    pub devnum: u8,
    idx: Mutex<std::collections::HashMap<u16, u8>>,
    lock: Mutex<()>,
    sw_id: AtomicU8,
}

impl Hidpp {
    pub fn new(t: Arc<Transport>, devnum: u8) -> Hidpp {
        Hidpp { t, devnum, idx: Mutex::new(Default::default()), lock: Mutex::new(()), sw_id: AtomicU8::new(0) }
    }

    pub fn request(&self, index: u8, func: u8, params: &[u8], timeout_ms: u64) -> Res<Vec<u8>> {
        let _g = self.lock.lock().unwrap();
        // a different software id each time (8-15), so a late answer isn't taken for this one
        let fnb = (func << 4) | 8 | (self.sw_id.fetch_add(1, Ordering::Relaxed) & 7);
        let mut msg = vec![0u8; self.t.long_len];
        msg[0] = 0x11;
        msg[1] = self.devnum;
        msg[2] = index;
        msg[3] = fnb;
        for (i, b) in params.iter().enumerate().take(self.t.long_len - 4) {
            msg[4 + i] = *b;
        }
        let rx = self.t.rx.lock().unwrap();
        while rx.try_recv().is_ok() {}
        self.t.write(msg)?;
        let end = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::NoReply);
            }
            let r = match rx.recv_timeout(left) {
                Ok(r) => r,
                Err(RecvTimeoutError::Timeout) => return Err(Error::NoReply),
                Err(_) => return Err(Error::Io("receiver closed".into())),
            };
            if r.len() < 7 || r[1] != self.devnum {
                continue;
            }
            if r[0] == 0x10 && r[2] == 0x8F && r[3] == index && r[4] == fnb {
                let code = r[5];
                if matches!(code, 4 | 8 | 9) {
                    return Err(Error::Offline(code));
                }
                return err(code, "");
            }
            if (r[0] == 0x11 || r[0] == 0x12) && r[2] == 0xFF && r[3] == index && r[4] == fnb {
                return err(r[5], format!("device error {}", r[5]));
            }
            if (r[0] == 0x11 || r[0] == 0x12) && r[2] == index && r[3] == fnb {
                let mut p = r[4..].to_vec();
                p.resize(16, 0);
                return Ok(p);
            }
        }
    }

    pub fn ping(&self) -> Res<(u8, u8)> {
        let r = self.request(0, 1, &[0, 0, 0x5A], 1000)?;
        Ok((r[0], r[1]))
    }

    pub fn index(&self, feature: u16) -> Res<u8> {
        if let Some(i) = self.idx.lock().unwrap().get(&feature) {
            return Ok(*i);
        }
        let r = self.request(0, 0, &[(feature >> 8) as u8, feature as u8], 1500)?;
        self.idx.lock().unwrap().insert(feature, r[0]);
        Ok(r[0])
    }

    pub fn has(&self, feature: u16) -> bool {
        matches!(self.index(feature), Ok(i) if i != 0)
    }

    pub fn call(&self, feature: u16, func: u8, params: &[u8]) -> Res<Vec<u8>> {
        let i = self.index(feature)?;
        if i == 0 {
            return err(9, format!("feature {feature:04X} not supported"));
        }
        self.request(i, func, params, 1500)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys() {
        let a = r"\\?\HID#VID_046D&PID_C54D&MI_02&Col01#7&1d5e3f2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let b = r"\\?\HID#VID_046D&PID_C54D&MI_02&Col02#7&1d5e3f2&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let c = r"\\?\HID#VID_046D&PID_C54D&MI_02&Col02#7&99aa11&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(device_key(a, 1), device_key(b, 1));
        assert_ne!(device_key(a, 1), device_key(c, 1));
    }
}
