//! Network cameras over RTSP: H.264, H.265 or motion JPEG.
//!
//! A thread of its own talks to the camera, so a slow network never holds up anything else.
//! Whoever wants pictures decodes the newest packets with the decoder that Windows has built in,
//! on the graphics card where possible.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use futures::StreamExt as _;
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use retina::client::{Credentials, PlayOptions, Session, SessionGroup, SessionOptions, SetupOptions};
use retina::codec::{CodecItem, FrameFormat};
use tokio::sync::oneshot;
use tokio::time::timeout;
use url::Url;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, Interface};

use crate::gpu::Gpu;
use crate::transform::{self, Converter, Picture, Step};

/// Told apart by the interface, which explains them in the user's language.
pub const REFUSED: &str = "the camera refused the user name or password";
pub const NO_H265: &str = "Windows has no H.265 decoder";

/// For connecting, and later the longest silence before the connection counts as lost.
const PATIENCE: Duration = Duration::from_secs(10);
/// Packets kept while nobody takes them, about two seconds.
const QUEUE: usize = 60;

pub fn is_network(link: &str) -> bool {
    link.starts_with("rtsp://")
}

/// Whether trying again is pointless. Many cameras lock the account after a few wrong passwords.
pub fn refused(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.to_string() == REFUSED)
}

/// Turns what somebody typed into a proper address. Forgives a missing `rtsp://` and special characters in the password.
pub fn address(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = match text.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("rtsp") => rest,
        Some(_) => return None,
        None => text,
    };
    let plain = Url::parse(&format!("rtsp://{rest}")).ok();
    // The same, if everything up to the last @ is the login. A / # ? or @ in the password would end the host too early.
    let escaped = rest.rsplit_once('@').and_then(|(login, host)| {
        let (user, password) = login.split_once(':')?;
        let escape = |s| utf8_percent_encode(s, NON_ALPHANUMERIC);
        Url::parse(&format!("rtsp://{}:{}@{host}", escape(user), escape(password))).ok()
    });
    let likely = |u: &&Url| u.fragment().is_none() && u.host_str().is_some_and(|h| h.contains(['.', ':']));
    let url = plain.as_ref().filter(likely).or(escaped.as_ref().filter(likely)).or(plain.as_ref()).or(escaped.as_ref())?.clone();
    (url.host_str().is_some_and(|h| !h.is_empty()) && !rest.contains(char::is_whitespace)).then(|| url.into())
}

/// What to call a camera: its address without the login.
pub fn name(link: &str) -> String {
    let Ok(url) = Url::parse(link) else { return "RTSP".into() };
    let port = url.port().map_or_else(String::new, |p| format!(":{p}"));
    format!("{}{port}{}", url.host_str().unwrap_or_default(), url.path().trim_end_matches('/'))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Codec {
    H264,
    H265,
    Jpeg,
}

struct Packet {
    codec: Codec,
    /// In units of 100 ns, as Media Foundation counts.
    time: i64,
    data: Vec<u8>,
}

pub struct Stream {
    packets: Receiver<Result<Packet>>,
    decoder: Option<(Codec, Decoder)>,
    /// When the last picture came, or the connection was started.
    last: Instant,
    /// Hangs up when dropped.
    _stop: oneshot::Sender<()>,
}

impl Stream {
    /// Returns at once; problems with the connection come out of `next`.
    pub fn open(link: &str) -> Result<Self> {
        let mut url = Url::parse(link).context("not a valid address")?;
        let decode = |s: &str| percent_decode_str(s).decode_utf8_lossy().into_owned();
        let login = (!url.username().is_empty()).then(|| Credentials { username: decode(url.username()), password: decode(url.password().unwrap_or_default()) });
        let _ = (url.set_username(""), url.set_password(None));
        let (sender, packets) = sync_channel(QUEUE);
        let (stop, stopped) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_io().enable_time().build()?;
        std::thread::Builder::new().name("rtsp".into()).spawn(move || runtime.block_on(async {
            let group = Arc::new(SessionGroup::default());
            let error = tokio::select! {
                e = receive(url, login, group.clone(), &sender) => e.err(),
                _ = stopped => None,
            };
            // Cameras allow only a few viewers, so say goodbye properly.
            let _ = timeout(Duration::from_secs(1), group.await_teardown()).await;
            if let Some(e) = error {
                let _ = sender.send(Err(e));
            }
        }))?;
        Ok(Self { packets, decoder: None, last: Instant::now(), _stop: stop })
    }

    /// Waits a moment for the next picture. Older ones that nobody took are skipped, so the delay never adds up.
    pub fn next(&mut self, gpu: &Gpu) -> Result<Option<Picture>> {
        let mut packet = match self.packets.recv_timeout(Duration::from_millis(100)) {
            Ok(packet) => Some(packet?),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => bail!("the camera hung up"),
        };
        let mut picture = None;
        for _ in 0..QUEUE {
            let Some(p) = packet else { break };
            if p.codec == Codec::Jpeg {
                picture = Some(Newest::Jpeg(p.data));
            } else {
                if self.decoder.as_ref().is_none_or(|d| d.0 != p.codec) {
                    self.decoder = Some((p.codec, Decoder::new(gpu, p.codec)?));
                }
                if let Some((_, decoder)) = &mut self.decoder
                    && let Some(sample) = decoder.decode(&p.data, p.time)?
                {
                    picture = Some(Newest::Sample(sample));
                }
            }
            packet = self.packets.try_recv().ok().transpose()?;
        }
        let picture = match (picture, &mut self.decoder) {
            (Some(Newest::Jpeg(data)), _) => {
                Some(transform::jpeg(&data)?)
            }
            (Some(Newest::Sample(sample)), Some((_, decoder))) => decoder.convert.convert(&sample)?,
            _ => None,
        };
        if picture.is_some() {
            self.last = Instant::now();
        } else if self.last.elapsed() > PATIENCE * 2 {
            bail!("the camera sends no picture");
        }
        Ok(picture)
    }
}

enum Newest {
    Jpeg(Vec<u8>),
    Sample(IMFSample),
}

/// Runs until the connection ends, which is always an error.
async fn receive(url: Url, login: Option<Credentials>, group: Arc<SessionGroup>, out: &SyncSender<Result<Packet>>) -> Result<()> {
    let explain = |e: retina::Error| match e.status_code() {
        Some(401 | 403) => anyhow::anyhow!(REFUSED),
        Some(404) => anyhow::anyhow!("the camera has no stream at this address"),
        // The rest of the message is for people with a network analyser.
        _ => anyhow::anyhow!("{}", e.to_string().lines().next().unwrap_or_default()),
    };
    let connect = async {
        let options = SessionOptions::default().creds(login).session_group(group).user_agent(crate::APP_NAME.into()).max_message_size(1 << 20);
        let mut session = Session::describe(url, options).await.map_err(explain)?;
        let kind = |s: &retina::client::Stream| match (s.media(), s.encoding_name()) {
            ("video", "h264") => Some(Codec::H264),
            ("video", "h265") => Some(Codec::H265),
            ("video", "jpeg") => Some(Codec::Jpeg),
            _ => None,
        };
        let (index, codec) = session.streams().iter().enumerate().find_map(|(i, s)| Some((i, kind(s)?))).context("the camera offers no H.264, H.265 or JPEG video")?;
        session.setup(index, SetupOptions::default().frame_format(FrameFormat::SIMPLE)).await.map_err(explain)?;
        let session = session.play(PlayOptions::default()).await.map_err(explain)?;
        Ok::<_, anyhow::Error>((session.demuxed().map_err(explain)?, codec))
    };
    let (mut session, codec) = timeout(PATIENCE, connect).await.context("the camera does not answer")??;
    // Decoding can only start at a complete picture, also after a gap.
    let mut complete = false;
    loop {
        let item = timeout(PATIENCE, session.next()).await.context("the camera went silent")?.context("the camera hung up")?;
        let CodecItem::VideoFrame(frame) = item.map_err(explain)? else { continue };
        complete |= codec == Codec::Jpeg || frame.is_random_access_point();
        if !complete {
            continue;
        }
        let time = (frame.timestamp().elapsed_secs() * 1e7) as i64;
        match out.try_send(Ok(Packet { codec, time, data: frame.into_data() })) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => complete = false,
            Err(TrySendError::Disconnected(_)) => return Ok(()),
        }
    }
}

/// H.264 or H.265 in, BGRA samples out.
struct Decoder {
    decode: Step,
    convert: Converter,
    /// The time of the newest picture; with B-frames some come late.
    newest: i64,
}

fn find(subtype: GUID) -> Result<Option<IMFTransform>> {
    let wanted = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype };
    let (mut list, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: The array and its interfaces are owned by us after the call.
    unsafe {
        MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER, Some(&wanted), None, &mut list, &mut count)?;
        let found: Vec<IMFActivate> = (0..count as usize).filter_map(|i| (*list.add(i)).take()).collect();
        CoTaskMemFree(Some(list.cast()));
        found.first().map(|a| Ok(a.ActivateObject()?)).transpose()
    }
}

impl Decoder {
    fn new(gpu: &Gpu, codec: Codec) -> Result<Self> {
        let subtype = if codec == Codec::H265 { MFVideoFormat_HEVC } else { MFVideoFormat_H264 };
        let decode = Step(find(subtype)?.context(if codec == Codec::H265 { NO_H265 } else { "Windows has no H.264 decoder" })?);
        // SAFETY: Standard transform setup with live interfaces.
        unsafe {
            let manager = transform::manager(gpu)?;
            // Without support for this it works in ordinary memory, and the converter follows.
            let _ = decode.0.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize);
            if let Ok(attributes) = decode.0.GetAttributes() {
                let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
            input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_MixedInterlaceOrProgressive.0 as u32)?;
            // The H.265 decoder insists on a size. The real one comes with the first packet.
            input.SetUINT64(&MF_MT_FRAME_SIZE, 1920 << 32 | 1080)?;
            decode.0.SetInputType(0, &input, 0)?;
            let mut decoder = Self { decode, convert: Converter::new(Some(manager))?, newest: i64::MIN };
            decoder.agree()?;
            decoder.decode.start()?;
            Ok(decoder)
        }
    }

    /// Takes the decoder's own picture format and sets the conversion up for it.
    fn agree(&mut self) -> Result<()> {
        // SAFETY: Live interfaces.
        unsafe {
            let types: Vec<IMFMediaType> = (0..).map_while(|i| self.decode.0.GetOutputAvailableType(0, i).ok()).collect();
            let plain = types.iter().find(|t| t.GetGUID(&MF_MT_SUBTYPE).is_ok_and(|s| s == MFVideoFormat_NV12));
            let raw = plain.or(types.first()).context("the decoder offers no picture format")?;
            self.decode.0.SetOutputType(0, raw, 0)?;
            self.convert.agree(raw)
        }
    }

    /// Returns the newest picture that is finished, if any.
    fn decode(&mut self, data: &[u8], time: i64) -> Result<Option<IMFSample>> {
        self.decode.feed(&transform::sample(data, time)?)?;
        let mut last = None;
        loop {
            match self.decode.take() {
                Ok(Some(sample)) => {
                    // SAFETY: Plain query.
                    let time = unsafe { sample.GetSampleTime() }.unwrap_or(i64::MAX);
                    if time >= self.newest {
                        self.newest = time;
                        last = Some(sample);
                    }
                }
                Ok(None) => return Ok(last),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    // Pictures in the old format can no longer be converted.
                    last = None;
                    self.agree()?;
                }
                Err(e) => return Err(e).context("the video cannot be decoded"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses_are_understood() {
        let same = "rtsp://admin:geheim@192.168.1.20:554/stream1?x=1";
        assert_eq!(address(same).as_deref(), Some(same));
        assert_eq!(address("  192.168.1.20/live ").as_deref(), Some("rtsp://192.168.1.20/live"));
        assert_eq!(address("RTSP://cam.local").as_deref(), Some("rtsp://cam.local"));
        for (bad, password) in [("rtsp://admin:a/b#c?d@10.0.0.5/live", "a/b#c?d"), ("admin:p@ss@10.0.0.5/live", "p@ss"), ("admin:50%@10.0.0.5/live", "50%"), ("admin:p@ss#1@10.0.0.5/live", "p@ss#1"), ("admin:p@ss/1@10.0.0.5/live", "p@ss/1"), ("admin:12/3@10.0.0.5/live", "12/3"), ("admin:p%40ss@10.0.0.5/live", "p@ss")] {
            let url = Url::parse(&address(bad).expect(bad)).expect("url");
            assert_eq!((url.host_str(), url.path(), url.username()), (Some("10.0.0.5"), "/live", "admin"), "{bad}");
            assert_eq!(percent_decode_str(url.password().expect("password")).decode_utf8_lossy(), password);
        }
        // An @ in the path is not a login.
        for good in ["rtsp://10.0.0.5:554/live@2", "rtsp://cam:554/live@1", "rtsp://admin:pw@10.0.0.5/live@2", "rtsp://admin:pw@localhost/live"] {
            assert_eq!(address(good).as_deref(), Some(good));
        }
        for bad in ["", "rtsp://", "http://192.168.1.20/video", "two words", "file:///c:/x"] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    #[test]
    fn names_never_show_the_password() {
        assert_eq!(name("rtsp://admin:geheim@192.168.1.20:8554/stream1/?x=1"), "192.168.1.20:8554/stream1");
        assert_eq!(name("rtsp://cam.local"), "cam.local");
    }

    #[test]
    fn only_a_refused_login_stops_trying() {
        assert!(refused(&anyhow::anyhow!(REFUSED).context("camera")));
        assert!(!refused(&anyhow::anyhow!("the camera does not answer")));
    }
}
