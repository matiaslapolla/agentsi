//! The speech of the pill.
//!
//! One thread renders each play one sentence at a time, with the local voice or through the
//! core with ElevenLabs, and puts the samples in a queue. The output stream plays from the
//! queue at the speed of the owner, so the first sentence plays while the next one renders. A stop empties the queue at once: the stream plays silence
//! from its next buffer, and the thread drops the jobs that the stop made old.
//!
//! The voice model loads at the first job, and drops when the keep time passes with no job.

use crate::keep::{Clock, KeepTime, Keeper, Policy, dropped_line};
use crate::link::{LinkEvent, LinkSender};
use crate::state::{Effect, Input, SpeechEvent};
use crate::stretch::Stretch;
use agentsi_proto::speech_api::{
    self, PlayState, ReportParams, SPEED_MAX, SPEED_MIN, SkipBy, SynthesizeParams, VoiceSpeakParams,
};
use agentsi_voice::Lang;
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, StreamConfig};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The rate of the voice.
pub const VOICE_RATE: u32 = agentsi_voice::tts::RATE;
/// How often the thread looks whether the queue played to its end.
const DRAIN_POLL: Duration = Duration::from_millis(10);
/// The sentences of ElevenLabs that wait behind the one that sounds.
const REMOTE_AHEAD: usize = 1;
/// The sound of the local voice that waits, in seconds. More would fill the memory with an
/// `@all` thread and use the CPU for sentences that a stop throws away.
const LOCAL_AHEAD: usize = 60;
/// The buffer that the pill asks of the stream: 20 ms. A stop is heard within about one buffer.
const BUFFER_SECONDS: f32 = 0.02;
/// How long the stream keeps running after the queue is empty. The device holds up to
/// about 2 buffers, and a pause keeps them: the end of the reply would be cut, and would
/// play at the next start. After this time the device holds only silence.
const TAIL: Duration = Duration::from_millis(60);
/// Why a play stopped before its first sound.
pub const REFUSED: &str = "The microphone was in use. Play it again.";
/// The line that the pill shows when the output device goes away.
pub const OUTPUT_LOST: &str = "The audio output stopped";

/// Makes the samples of a sentence on this machine.
pub trait Engine {
    fn set_language(&mut self, lang: Lang) -> Result<(), String>;
    /// The voice of an agent, and one warning for each fallback.
    fn voice_for(&self, agent: &str) -> (String, Vec<String>);
    /// One sentence at [`VOICE_RATE`].
    fn render(&mut self, voice: &str, sentence: &str) -> Result<Vec<f32>, String>;
}

impl Engine for agentsi_voice::tts::Voice {
    fn set_language(&mut self, lang: Lang) -> Result<(), String> {
        agentsi_voice::tts::Voice::set_language(self, lang).map_err(|e| e.to_string())
    }

    fn voice_for(&self, agent: &str) -> (String, Vec<String>) {
        agentsi_voice::tts::Voice::voice_for(self, agent)
    }

    fn render(&mut self, voice: &str, sentence: &str) -> Result<Vec<f32>, String> {
        let spoken = self.respell(sentence);
        agentsi_voice::tts::Voice::render(self, voice, &spoken).map_err(|e| e.to_string())
    }
}

/// Asks the core for one sentence of ElevenLabs. `None` when the second argument says that the
/// play stopped. An error means that the local voice speaks the sentence: the core has told the
/// owner why.
pub type Remote =
    Box<dyn Fn(&SynthesizeParams, &dyn Fn() -> bool) -> Option<Result<Vec<f32>, String>> + Send>;

/// Takes the state of each play to the core. It never blocks: the audio thread calls it.
pub type Reporter = Arc<dyn Fn(ReportParams) + Send + Sync>;

/// The stream that plays the queue.
pub trait Output {
    fn rate(&self) -> u32;
    fn play(&mut self) -> Result<(), String>;
    fn pause(&mut self);
}

/// Called at the first job, and again at a job after a failed load or a drop.
pub type OpenEngine = Box<dyn FnMut() -> Result<Box<dyn Engine>, String> + Send>;
pub type OpenOutput = Box<dyn Fn(Arc<Shared>) -> Result<Box<dyn Output>, String> + Send>;

fn unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

/// The place of a sentence: the ticket of its play, its part, and its index in the part.
type Place = (u64, u32, u32);

/// The sound of one sentence, at the rate of the stream.
struct Sound {
    place: Place,
    play: Arc<str>,
    engine: speech_api::Engine,
    samples: Vec<f32>,
    /// The core knows that the sentence sounds.
    told: bool,
}

struct Queue {
    sounds: VecDeque<Sound>,
    stretch: Stretch,
    /// The sentence that sounds, or that sounded last.
    current: Place,
    /// The sentences before this place are skipped.
    skip: Place,
    /// The plays with no end yet.
    live: Vec<Arc<str>>,
}

impl Queue {
    /// The next sample of the stream, or `None` when the queue is empty.
    fn next(&mut self, speed: f32, report: &Reporter) -> Option<f32> {
        loop {
            let sound = self.sounds.front_mut()?;
            if !sound.told {
                sound.told = true;
                self.current = sound.place;
                // A reply that waited behind another one starts: the one before has played.
                if let Some(before) = self.live.iter().position(|p| *p == sound.play) {
                    for play in self.live.drain(..before) {
                        report(ended(&play, PlayState::Done, None));
                    }
                }
                report(ReportParams {
                    play: sound.play.to_string(),
                    state: PlayState::Playing,
                    part: sound.place.1,
                    sentence: sound.place.2,
                    engine: sound.engine,
                    error: None,
                });
            }
            if let Some(sample) = self.stretch.next(&sound.samples, speed) {
                return Some(sample);
            }
            self.sounds.pop_front();
            self.stretch.reset();
        }
    }

    fn clear(&mut self) {
        self.sounds.clear();
        self.stretch.reset();
    }

    fn queued(&self) -> usize {
        let all: usize = self.sounds.iter().map(|s| s.samples.len()).sum();
        all.saturating_sub(self.stretch.consumed())
    }
}

/// What the speech thread, the window thread and the stream share.
pub struct Shared {
    /// Grows at each stop. A job of an older epoch is dropped.
    epoch: AtomicU64,
    queue: Mutex<Queue>,
    /// The speed of the speech, as the bits of an `f32`.
    speed: AtomicU32,
    /// The stream reported an error, so the next job opens a new one.
    broken: AtomicBool,
    /// A new sound starts, for the timing line of `AGENTSI_PILL_STATS`.
    fresh: AtomicBool,
    /// A stop emptied the queue, for the timing line of `AGENTSI_PILL_STATS`.
    silenced: AtomicBool,
    report: Reporter,
    stats: bool,
}

impl Shared {
    pub fn new(report: Reporter, stats: bool) -> Shared {
        Shared {
            epoch: AtomicU64::new(0),
            queue: Mutex::new(Queue {
                sounds: VecDeque::new(),
                stretch: Stretch::new(VOICE_RATE),
                current: (0, 0, 0),
                skip: (0, 0, 0),
                live: Vec::new(),
            }),
            speed: AtomicU32::new(1.0f32.to_bits()),
            broken: AtomicBool::new(false),
            fresh: AtomicBool::new(false),
            silenced: AtomicBool::new(false),
            report,
            stats,
        }
    }

    fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The samples that did not play yet.
    pub fn queued(&self) -> usize {
        self.queue().queued()
    }

    /// The sentences that did not play to their end yet.
    fn sentences(&self) -> usize {
        self.queue().sounds.len()
    }

    fn set_rate(&self, rate: u32) {
        self.queue().stretch = Stretch::new(rate);
    }

    /// The new speed of the sound that plays and of all that follows.
    pub fn set_speed(&self, speed: f32) {
        let speed = speed.clamp(SPEED_MIN, SPEED_MAX);
        self.speed.store(speed.to_bits(), Ordering::SeqCst);
    }

    /// Adds the sound of a sentence of the job of `epoch`, after `gap` zeros when sound still
    /// plays. `false` when a stop made the job old. A skipped sentence adds nothing.
    fn push(&self, epoch: u64, gap: usize, mut sound: Sound) -> bool {
        let mut queue = self.queue();
        if self.epoch() != epoch {
            return false;
        }
        if sound.place < queue.skip {
            return true;
        }
        if queue.queued() == 0 {
            self.fresh.store(true, Ordering::SeqCst);
        } else {
            sound.samples.splice(0..0, std::iter::repeat_n(0.0, gap));
        }
        queue.sounds.push_back(sound);
        true
    }

    fn skipped(&self, place: Place) -> bool {
        place < self.queue().skip
    }

    /// Goes to the next sentence or the next part.
    fn skip(&self, by: SkipBy) {
        let mut queue = self.queue();
        let (ticket, part, sentence) = queue.sounds.front().map_or(queue.current, |s| s.place);
        queue.skip = match by {
            SkipBy::Sentence => (ticket, part, sentence + 1),
            SkipBy::Part => (ticket, part + 1, 0),
        };
        queue.current = queue.skip;
        while queue.sounds.front().is_some_and(|s| s.place < queue.skip) {
            queue.sounds.pop_front();
        }
        queue.stretch.reset();
    }

    /// Reports the end of a play, once.
    fn end(&self, play: &str, state: PlayState, error: Option<String>) {
        let mut queue = self.queue();
        let Some(i) = queue.live.iter().position(|p| &**p == play) else {
            return;
        };
        // The replies before this one have played: one of them can wait for a sound of this one
        // that never came.
        for before in queue.live.drain(..i) {
            (self.report)(ended(&before, PlayState::Done, None));
        }
        queue.live.remove(0);
        (self.report)(ended(play, state, error));
    }

    fn stop(&self, error: Option<String>) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        let mut queue = self.queue();
        queue.clear();
        for play in std::mem::take(&mut queue.live) {
            let state = match error {
                Some(_) => PlayState::Failed,
                None => PlayState::Stopped,
            };
            (self.report)(ended(&play, state, error.clone()));
        }
        drop(queue);
        self.silenced.store(true, Ordering::SeqCst);
    }

    fn clear(&self) {
        self.queue().clear();
    }

    /// Fills one buffer of the stream: each frame gets the next sample on every channel,
    /// or silence when the queue is empty.
    pub fn fill<T: Sample + FromSample<f32>>(&self, out: &mut [T], channels: usize) {
        let mut sound = false;
        let speed = f32::from_bits(self.speed.load(Ordering::SeqCst));
        {
            let mut queue = self.queue();
            for frame in out.chunks_mut(channels.max(1)) {
                let s = queue.next(speed, &self.report).unwrap_or(0.0);
                sound |= s != 0.0;
                frame.fill(T::from_sample(s));
            }
        }
        if self.stats && sound && self.fresh.swap(false, Ordering::SeqCst) {
            eprintln!("agentsi-pill: first sound at {}", unix_nanos());
        }
        self.mark_silence();
    }

    /// The first buffer after a stop, or the pause of the stream, whichever comes first.
    fn mark_silence(&self) {
        if self.silenced.swap(false, Ordering::SeqCst) && self.stats {
            eprintln!("agentsi-pill: silence at {}", unix_nanos());
        }
    }
}

fn ended(play: &str, state: PlayState, error: Option<String>) -> ReportParams {
    ReportParams {
        play: play.to_owned(),
        state,
        part: 0,
        sentence: 0,
        engine: speech_api::Engine::default(),
        error,
    }
}

struct Job {
    ticket: u64,
    epoch: u64,
    speech: VoiceSpeakParams,
}

enum Msg {
    Speak(Job),
    Keep(KeepTime),
    Voices,
}

/// The speech of the pill. The window thread calls it for each effect.
pub struct Speaker {
    jobs: Mutex<mpsc::Sender<Msg>>,
    shared: Arc<Shared>,
}

impl Speaker {
    /// Starts the speech thread. It opens the engine at the first job, or at once when the
    /// keep time is "Load at start", and the output stream at the first job.
    pub fn start(
        open_engine: OpenEngine,
        open_output: OpenOutput,
        remote: Remote,
        report: Reporter,
        events: LinkSender,
        policy: Policy,
        stats: bool,
    ) -> Speaker {
        let shared = Arc::new(Shared::new(report, stats));
        let (tx, rx) = mpsc::channel();
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("speech".into())
            .spawn(move || {
                Worker {
                    shared: thread_shared,
                    jobs: rx,
                    events,
                    open_output,
                    output: None,
                    open_engine,
                    remote,
                    keeper: Keeper::new(policy.keep),
                    clock: policy.clock,
                }
                .run()
            })
            .expect("the OS starts a thread");
        Speaker {
            jobs: Mutex::new(tx),
            shared,
        }
    }

    fn send(&self, msg: Msg) {
        let _ = self
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(msg);
    }

    /// A new keep time for the voice model. It applies at once.
    pub fn set_keep(&self, keep: KeepTime) {
        self.send(Msg::Keep(keep));
    }

    /// The voices of the settings changed. The next job uses them.
    pub fn reload_voices(&self) {
        self.send(Msg::Voices);
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    pub fn speak(&self, ticket: u64, speech: &VoiceSpeakParams) {
        self.shared.set_speed(speech.speed);
        self.shared.queue().live.push(speech.play.as_str().into());
        self.send(Msg::Speak(Job {
            ticket,
            epoch: self.shared.epoch(),
            speech: speech.clone(),
        }));
    }

    /// Silence from the next buffer of the stream, and no more sound from the jobs so far.
    pub fn stop(&self) {
        self.shared.stop(None);
    }

    pub fn effect(&self, effect: &Effect) {
        match effect {
            Effect::StartSpeech { ticket, speech } => self.speak(*ticket, speech),
            Effect::StopSpeech { error } => self.shared.stop(error.clone()),
            Effect::SkipSpeech { by } => self.shared.skip(*by),
            Effect::SetSpeed(speed) => self.shared.set_speed(*speed),
            Effect::RefuseSpeech { play } => {
                (self.shared.report)(ended(play, PlayState::Stopped, Some(REFUSED.into())))
            }
            Effect::StopRecording
            | Effect::StartRecording { .. }
            | Effect::FinishRecording { .. }
            | Effect::CancelRecording
            | Effect::Listen { .. }
            | Effect::EndConversation => {}
        }
    }
}

type Loaded = Option<Box<dyn Engine>>;

/// What a wait for a message gave.
enum Got {
    Job(Job),
    /// A new keep time, or the end of the wait limit.
    Woke,
    Gone,
}

struct Worker {
    shared: Arc<Shared>,
    jobs: mpsc::Receiver<Msg>,
    events: LinkSender,
    open_output: OpenOutput,
    output: Option<Box<dyn Output>>,
    open_engine: OpenEngine,
    remote: Remote,
    keeper: Keeper,
    clock: Clock,
}

impl Worker {
    fn report(&self, ticket: u64, event: SpeechEvent) {
        let _ = self
            .events
            .unbounded_send(LinkEvent::Input(Input::Speech { ticket, event }));
    }

    /// The play is reported first: the window answers a failure with a stop of all plays.
    fn fail(&self, job: &Job, error: String) {
        self.shared
            .end(&job.speech.play, PlayState::Failed, Some(error.clone()));
        self.report(job.ticket, SpeechEvent::Failed(error));
    }

    fn done(&self, job: &Job) {
        self.shared.end(&job.speech.play, PlayState::Done, None);
        self.report(job.ticket, SpeechEvent::Done);
    }

    fn now(&self) -> Instant {
        (self.clock)()
    }

    /// The engine, opened now if it is not loaded. For a job, the pill learns of the load, so
    /// that its wait for the first sound covers it.
    fn load<'a>(
        &mut self,
        engine: &'a mut Loaded,
        for_job: bool,
    ) -> Result<&'a mut Box<dyn Engine>, String> {
        if engine.is_none() {
            let opened = Instant::now();
            if for_job {
                self.loading(true);
            }
            let result = (self.open_engine)();
            if for_job {
                self.loading(false);
            }
            match result {
                Ok(e) => {
                    eprintln!("agentsi-pill: voice ready in {:?}", opened.elapsed());
                    *engine = Some(e);
                    let now = self.now();
                    self.keeper.used(now);
                }
                Err(e) => {
                    eprintln!("agentsi-pill: the voice cannot start: {e}");
                    return Err(e);
                }
            }
        }
        Ok(engine.as_mut().expect("set above"))
    }

    /// The first sentence starts again with the local voice, so its time limit does too.
    fn again(&self) {
        let _ = self
            .events
            .unbounded_send(LinkEvent::Input(Input::StartsAgain));
    }

    fn loading(&self, on: bool) {
        let _ = self
            .events
            .unbounded_send(LinkEvent::Input(Input::Loading(on)));
    }

    fn set_keep(&mut self, keep: KeepTime, engine: &mut Loaded) {
        self.keeper.set(keep);
        if keep.loads_at_start() {
            let _ = self.load(engine, false);
        }
    }

    /// Waits for the next message, at most `limit`. A new keep time applies here.
    fn recv(&mut self, limit: Option<Duration>, engine: &mut Loaded) -> Got {
        let msg = match limit {
            None => self.jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(limit) => self.jobs.recv_timeout(limit),
        };
        match msg {
            Ok(Msg::Speak(job)) => Got::Job(job),
            Ok(Msg::Keep(keep)) => {
                self.set_keep(keep, engine);
                Got::Woke
            }
            Ok(Msg::Voices) => {
                if engine.take().is_some() {
                    self.keeper.dropped();
                    if self.keeper.keep().loads_at_start() {
                        let _ = self.load(engine, false);
                    }
                }
                Got::Woke
            }
            Err(RecvTimeoutError::Timeout) => Got::Woke,
            Err(RecvTimeoutError::Disconnected) => Got::Gone,
        }
    }

    fn run(mut self) {
        let mut engine: Loaded = None;
        if self.keeper.keep().loads_at_start() {
            let _ = self.load(&mut engine, false);
        }
        let mut next: Option<Job> = None;
        loop {
            let job = match next.take() {
                Some(job) => job,
                None => match self.idle(&mut engine) {
                    Some(job) => job,
                    None => return,
                },
            };
            if job.epoch != self.shared.epoch() {
                continue;
            }
            let result = self.speak(&mut engine, &job);
            let now = self.now();
            self.keeper.used(now);
            match result {
                Ok(true) => next = self.drain(&job, &mut engine),
                Ok(false) => {}
                Err(e) => {
                    eprintln!("agentsi-pill: the speech failed: {e}");
                    // The sentences before the failure must not play on, and the stream must pause.
                    self.shared.clear();
                    self.fail(&job, e);
                }
            }
        }
    }

    /// Waits for the next job. With an empty queue, the stream plays silence for `TAIL`
    /// and then pauses. Then the wait lasts until the drop time of the engine, or has no limit
    /// with no engine loaded. `None` when the speaker is gone.
    fn idle(&mut self, engine: &mut Loaded) -> Option<Job> {
        if self.output.is_some() && self.shared.queued() == 0 {
            let end = Instant::now() + TAIL;
            loop {
                match self.recv(Some(end.saturating_duration_since(Instant::now())), engine) {
                    Got::Job(job) => return Some(job),
                    Got::Gone => return None,
                    Got::Woke if Instant::now() < end => {}
                    Got::Woke => break,
                }
            }
            if let Some(output) = self.output.as_mut() {
                output.pause();
            }
            self.shared.mark_silence();
        }
        loop {
            let now = self.now();
            if engine.is_some() && self.keeper.due(now) {
                *engine = None;
                agentsi_voice::release_memory();
                self.keeper.dropped();
                eprintln!("{}", dropped_line("voice", self.keeper.keep()));
            }
            let limit = if engine.is_some() {
                self.keeper.wait(now)
            } else {
                None
            };
            match self.recv(limit, engine) {
                Got::Job(job) => return Some(job),
                Got::Woke => {}
                Got::Gone => return None,
            }
        }
    }

    fn output(&mut self) -> Result<&mut Box<dyn Output>, String> {
        if self.shared.broken.swap(false, Ordering::SeqCst) {
            self.output = None;
            self.shared.clear();
        }
        if self.output.is_none() {
            let output = (self.open_output)(self.shared.clone())?;
            self.shared.set_rate(output.rate());
            self.output = Some(output);
        }
        Ok(self.output.as_mut().expect("set above"))
    }

    /// Renders and queues each sentence of `job`. `Ok(false)` when a stop made it old.
    fn speak(&mut self, engine: &mut Loaded, job: &Job) -> Result<bool, String> {
        let rate = self.output()?.rate();
        let gap = (agentsi_voice::tts::SENTENCE_GAP * rate as f32) as usize;
        let play: Arc<str> = job.speech.play.as_str().into();
        {
            let mut queue = self.shared.queue();
            if queue.sounds.is_empty() {
                queue.current = (job.ticket, 0, 0);
            }
        }
        let mut remote = job.speech.engine == speech_api::Engine::Elevenlabs;
        let mut playing = false;
        for (p, part) in (0..).zip(&job.speech.parts) {
            for (n, sentence) in (0..).zip(&part.sentences) {
                let place = (job.ticket, p, n);
                if !self.room(job, remote.then_some(REMOTE_AHEAD), rate)? {
                    return Ok(false);
                }
                if self.shared.skipped(place) {
                    continue;
                }
                let mut spoken = None;
                if remote {
                    match self.render_remote(job, p, n) {
                        None => return Ok(false),
                        Some(Ok(samples)) => {
                            spoken = Some((samples, speech_api::Engine::Elevenlabs))
                        }
                        Some(Err(e)) => {
                            eprintln!("agentsi-pill: the local voice speaks: {e}");
                            remote = false;
                            if !playing {
                                self.again();
                            }
                        }
                    }
                }
                let (samples, by) = match spoken {
                    Some(spoken) => spoken,
                    None => {
                        let engine = self.local(engine, job)?;
                        let (voice, warnings) = engine.voice_for(&part.agent);
                        for w in warnings.iter().filter(|_| n == 0) {
                            eprintln!("agentsi-pill: {w}");
                        }
                        let samples = engine.render(&voice, sentence)?;
                        (samples, speech_api::Engine::Local)
                    }
                };
                if samples.is_empty() {
                    continue;
                }
                let sound = Sound {
                    place,
                    play: play.clone(),
                    engine: by,
                    samples: resample(&samples, VOICE_RATE, rate),
                    told: false,
                };
                if !self.shared.push(job.epoch, gap, sound) {
                    return Ok(false);
                }
                if !playing && self.shared.sentences() > 0 {
                    playing = true;
                    self.output()?.play()?;
                    self.report(job.ticket, SpeechEvent::Playing);
                }
            }
        }
        Ok(true)
    }

    /// Waits until the queue has room for the next sentence: at most `sentences` wait, or else
    /// [`LOCAL_AHEAD`]. `Ok(false)` when a stop made the job old. A lost device is an error here
    /// too, because its queue never empties.
    fn room(&self, job: &Job, sentences: Option<usize>, rate: u32) -> Result<bool, String> {
        loop {
            if self.shared.epoch() != job.epoch {
                return Ok(false);
            }
            if self.shared.broken.load(Ordering::SeqCst) {
                return Err(OUTPUT_LOST.into());
            }
            let full = match sentences {
                // Each sentence costs credits, so only the next ones are asked for.
                Some(n) => self.shared.sentences() > n,
                None => self.shared.queued() > LOCAL_AHEAD * rate as usize,
            };
            if !full {
                return Ok(true);
            }
            std::thread::sleep(DRAIN_POLL);
        }
    }

    /// `None` when a stop came first.
    fn render_remote(
        &self,
        job: &Job,
        part: u32,
        sentence: u32,
    ) -> Option<Result<Vec<f32>, String>> {
        let old = || self.shared.epoch() != job.epoch;
        let place = (job.ticket, part, sentence);
        let ask = SynthesizeParams {
            play: job.speech.play.clone(),
            part,
            sentence,
        };
        (self.remote)(&ask, &|| old() || self.shared.skipped(place)).or_else(|| {
            // A skip ends the request too, and the play goes on.
            (!old()).then(|| Ok(Vec::new()))
        })
    }

    /// The local voice, in the language of `job`.
    fn local<'a>(
        &mut self,
        engine: &'a mut Loaded,
        job: &Job,
    ) -> Result<&'a mut Box<dyn Engine>, String> {
        let engine = self.load(engine, true)?;
        engine.set_language(Lang::from_code(&job.speech.language).unwrap_or_default())?;
        Ok(engine)
    }

    /// Waits until the queue played to its end, then reports `Done`. A new job that comes
    /// first is returned, so it renders while the queue still plays.
    fn drain(&mut self, job: &Job, engine: &mut Loaded) -> Option<Job> {
        match self.recv(Some(Duration::ZERO), engine) {
            Got::Job(next) => return Some(next),
            Got::Gone => return None,
            Got::Woke => {}
        }
        loop {
            if self.shared.epoch() != job.epoch {
                return None;
            }
            // A lost device calls the error callback once and never asks for samples again.
            if self.shared.broken.load(Ordering::SeqCst) {
                self.shared.clear();
                self.fail(job, OUTPUT_LOST.into());
                return None;
            }
            if self.shared.queued() == 0 {
                let end = Instant::now() + TAIL;
                loop {
                    match self.recv(Some(end.saturating_duration_since(Instant::now())), engine) {
                        Got::Job(next) => return Some(next),
                        Got::Gone => return None,
                        Got::Woke if Instant::now() < end => {}
                        Got::Woke => {
                            let now = self.now();
                            self.keeper.used(now);
                            self.done(job);
                            return None;
                        }
                    }
                }
            }
            match self.recv(Some(DRAIN_POLL), engine) {
                Got::Job(next) => return Some(next),
                Got::Woke => {}
                Got::Gone => return None,
            }
        }
    }
}

/// Linear resampling. Kokoro speech has little above 8 kHz, so this is enough for 24 to 48 kHz.
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let len = (samples.len() as u64 * u64::from(to) / u64::from(from)) as usize;
    let step = f64::from(from) / f64::from(to);
    (0..len)
        .map(|i| {
            let x = i as f64 * step;
            let k = x as usize;
            let t = (x - k as f64) as f32;
            let a = samples[k.min(samples.len() - 1)];
            let b = samples[(k + 1).min(samples.len() - 1)];
            a + (b - a) * t
        })
        .collect()
}

/// Opens the Kokoro voice with the standard folders and `espeak-ng`.
pub fn open_voice() -> OpenEngine {
    Box::new(|| {
        use agentsi_voice::tts::{Options, Voice};
        let settings = crate::link::settings().unwrap_or_else(|e| {
            eprintln!("agentsi-pill: the voices of the settings were not read: {e}");
            Default::default()
        });
        Voice::open(Options {
            settings,
            ..Options::standard()
        })
        .map(|v| Box::new(v) as Box<dyn Engine>)
        .map_err(|e| e.to_string())
    })
}

struct CpalOutput {
    stream: cpal::Stream,
    rate: u32,
}

impl Output for CpalOutput {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn play(&mut self) -> Result<(), String> {
        self.stream.play().map_err(|e| e.to_string())
    }

    fn pause(&mut self) {
        // A host that cannot pause plays silence instead.
        let _ = self.stream.pause();
    }
}

/// The sample formats that the pill writes, in order of preference.
const FORMATS: [SampleFormat; 8] = [
    SampleFormat::F32,
    SampleFormat::I16,
    SampleFormat::I32,
    SampleFormat::U16,
    SampleFormat::F64,
    SampleFormat::U8,
    SampleFormat::I8,
    SampleFormat::U32,
];

/// A stream at 24 kHz if the device takes it, else at its default rate. `f32` first.
fn pick(device: &cpal::Device) -> Result<(StreamConfig, SampleFormat), String> {
    let configs: Vec<_> = device
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .filter(|c| FORMATS.contains(&c.sample_format()))
        .collect();
    let at_voice_rate = FORMATS.iter().find_map(|f| {
        configs
            .iter()
            .filter(|c| c.sample_format() == *f)
            .find_map(|c| (*c).try_with_sample_rate(VOICE_RATE))
    });
    let supported = match at_voice_rate {
        Some(c) => c,
        None => device.default_output_config().map_err(|e| e.to_string())?,
    };
    let mut config = supported.config();
    let want = (supported.sample_rate() as f32 * BUFFER_SECONDS) as u32;
    if let cpal::SupportedBufferSize::Range { min, max } = supported.buffer_size() {
        config.buffer_size = cpal::BufferSize::Fixed(want.clamp(*min, *max));
    }
    Ok((config, supported.sample_format()))
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let on_error = shared.clone();
    device
        .build_output_stream(
            *config,
            move |out: &mut [T], _| shared.fill(out, channels),
            move |e| {
                eprintln!("agentsi-pill: the output stream failed: {e}");
                on_error.broken.store(true, Ordering::SeqCst);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// Opens the output device that the settings name. The stream starts paused.
pub fn open_cpal(devices: crate::config::Devices) -> OpenOutput {
    Box::new(move |shared| {
        let wanted = devices
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .output
            .clone();
        let device = crate::audio::output_device(wanted.as_deref())?;
        let (config, format) = pick(&device)?;
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, &config, shared),
            SampleFormat::I16 => build::<i16>(&device, &config, shared),
            SampleFormat::I32 => build::<i32>(&device, &config, shared),
            SampleFormat::U16 => build::<u16>(&device, &config, shared),
            SampleFormat::F64 => build::<f64>(&device, &config, shared),
            SampleFormat::U8 => build::<u8>(&device, &config, shared),
            SampleFormat::I8 => build::<i8>(&device, &config, shared),
            SampleFormat::U32 => build::<u32>(&device, &config, shared),
            other => Err(format!("the output device wants samples of type {other}")),
        }?;
        let _ = stream.pause();
        if crate::stats_enabled() {
            eprintln!(
                "agentsi-pill: output {} Hz, {} channels, {:?}, buffer {:?}",
                config.sample_rate, config.channels, format, config.buffer_size
            );
        }
        Ok(Box::new(CpalOutput {
            stream,
            rate: config.sample_rate,
        }) as Box<dyn Output>)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keep::FakeClock;
    use agentsi_proto::speech_api::SpeakPart;
    use futures::channel::mpsc::{UnboundedReceiver, unbounded};
    use std::sync::atomic::AtomicUsize;

    /// Renders each sentence as 2400 samples of its number. It waits for `gate`
    /// before each sentence after the first, and records the queue length at each render.
    struct Fake {
        renders: Arc<Mutex<Vec<(String, usize)>>>,
        shared: Arc<Mutex<Option<Arc<Shared>>>>,
        gate: Arc<(Mutex<usize>, std::sync::Condvar)>,
        fail_on: Option<&'static str>,
        drops: Arc<AtomicUsize>,
        langs: Arc<Mutex<Vec<Lang>>>,
    }

    /// A play of the pm, one sentence for each line.
    fn lines(ticket: u64, text: &str) -> VoiceSpeakParams {
        VoiceSpeakParams {
            play: format!("p{ticket}"),
            terminal: None,
            language: "en".into(),
            speed: 1.0,
            engine: speech_api::Engine::Local,
            parts: vec![SpeakPart {
                agent: "pm".into(),
                sentences: text.lines().map(str::to_owned).collect(),
            }],
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Engine for Fake {
        fn set_language(&mut self, lang: Lang) -> Result<(), String> {
            self.langs.lock().unwrap().push(lang);
            Ok(())
        }

        fn voice_for(&self, role: &str) -> (String, Vec<String>) {
            (format!("voice-of-{role}"), Vec::new())
        }

        fn render(&mut self, _voice: &str, sentence: &str) -> Result<Vec<f32>, String> {
            if self.fail_on == Some(sentence) {
                return Err(format!("cannot say {sentence}"));
            }
            let queued = self
                .shared
                .lock()
                .unwrap()
                .as_ref()
                .map_or(0, |s| s.queued());
            let n = {
                let mut renders = self.renders.lock().unwrap();
                renders.push((sentence.to_owned(), queued));
                renders.len()
            };
            if n > 1 {
                let (lock, cv) = &*self.gate;
                let mut open = lock.lock().unwrap();
                while *open < n {
                    open = cv.wait(open).unwrap();
                }
            }
            Ok(vec![n as f32; 2400])
        }
    }

    struct Sink {
        plays: Arc<AtomicUsize>,
        pauses: Arc<AtomicUsize>,
    }

    impl Output for Sink {
        fn rate(&self) -> u32 {
            VOICE_RATE
        }
        fn play(&mut self) -> Result<(), String> {
            self.plays.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn pause(&mut self) {
            self.pauses.fetch_add(1, Ordering::SeqCst);
        }
    }

    struct Rig {
        speaker: Speaker,
        events: UnboundedReceiver<LinkEvent>,
        renders: Arc<Mutex<Vec<(String, usize)>>>,
        gate: Arc<(Mutex<usize>, std::sync::Condvar)>,
        plays: Arc<AtomicUsize>,
        pauses: Arc<AtomicUsize>,
        reports: Arc<Mutex<Vec<ReportParams>>>,
        langs: Arc<Mutex<Vec<Lang>>>,
        /// The engine opens and drops so far.
        opens: Arc<AtomicUsize>,
        drops: Arc<AtomicUsize>,
    }

    fn rig(fail_on: Option<&'static str>, engine_error: Option<&'static str>) -> Rig {
        rig_with(fail_on, engine_error, Policy::new(KeepTime::default()))
    }

    fn rig_with(
        fail_on: Option<&'static str>,
        engine_error: Option<&'static str>,
        policy: Policy,
    ) -> Rig {
        rig_remote(
            fail_on,
            engine_error,
            policy,
            Box::new(|_, _| panic!("a local play asks for no remote sentence")),
        )
    }

    fn rig_remote(
        fail_on: Option<&'static str>,
        engine_error: Option<&'static str>,
        policy: Policy,
        remote: Remote,
    ) -> Rig {
        let reports = Arc::new(Mutex::new(Vec::new()));
        let told = reports.clone();
        let report: Reporter = Arc::new(move |r| told.lock().unwrap().push(r));
        let langs = Arc::new(Mutex::new(Vec::new()));
        let l = langs.clone();
        let renders = Arc::new(Mutex::new(Vec::new()));
        let shared_slot = Arc::new(Mutex::new(None));
        let gate = Arc::new((Mutex::new(1), std::sync::Condvar::new()));
        let plays = Arc::new(AtomicUsize::new(0));
        let pauses = Arc::new(AtomicUsize::new(0));
        let opens = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        let (r, slot, g, o, d) = (
            renders.clone(),
            shared_slot.clone(),
            gate.clone(),
            opens.clone(),
            drops.clone(),
        );
        let open_engine: OpenEngine = Box::new(move || {
            o.fetch_add(1, Ordering::SeqCst);
            match engine_error {
                Some(e) => Err(e.to_owned()),
                None => Ok(Box::new(Fake {
                    renders: r.clone(),
                    shared: slot.clone(),
                    gate: g.clone(),
                    fail_on,
                    drops: d.clone(),
                    langs: l.clone(),
                }) as Box<dyn Engine>),
            }
        });
        let sink_plays = plays.clone();
        let sink_pauses = pauses.clone();
        let open_output: OpenOutput = Box::new(move |shared| {
            *shared_slot.lock().unwrap() = Some(shared);
            Ok(Box::new(Sink {
                plays: sink_plays.clone(),
                pauses: sink_pauses.clone(),
            }) as Box<dyn Output>)
        });
        let (tx, events) = unbounded();
        Rig {
            speaker: Speaker::start(open_engine, open_output, remote, report, tx, policy, false),
            events,
            renders,
            gate,
            plays,
            pauses,
            reports,
            langs,
            opens,
            drops,
        }
    }

    impl Rig {
        fn open_gate(&self, upto: usize) {
            let (lock, cv) = &*self.gate;
            *lock.lock().unwrap() = upto;
            cv.notify_all();
        }

        fn next_event(&mut self) -> Input {
            let start = std::time::Instant::now();
            loop {
                if let Ok(event) = self.events.try_recv() {
                    match event {
                        LinkEvent::Input(Input::Loading(_)) => {}
                        LinkEvent::Input(input) => return input,
                        other => panic!("not a speech event: {other:?}"),
                    }
                }
                assert!(start.elapsed() < Duration::from_secs(5), "no speech event");
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        /// Plays what is queued, as the stream would.
        fn play_all(&self) -> Vec<f32> {
            let mut out = vec![0.0f32; self.speaker.shared().queued()];
            self.speaker.shared().fill(&mut out, 1);
            out
        }
    }

    fn wait_for(mut cond: impl FnMut() -> bool) {
        let start = std::time::Instant::now();
        while !cond() {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn the_first_sentence_plays_before_the_last_renders() {
        let mut rig = rig(None, None);
        rig.speaker.speak(1, &lines(1, "one\ntwo\nthree"));
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Playing
            }
        );
        // Sentence two waits at the gate, and sentence one is already in the queue.
        wait_for(|| rig.renders.lock().unwrap().len() == 2);
        assert_eq!(rig.speaker.shared().queued(), 2400);
        assert_eq!(rig.plays.load(Ordering::SeqCst), 1);
        rig.open_gate(3);
        wait_for(|| rig.renders.lock().unwrap().len() == 3);
        let renders = rig.renders.lock().unwrap().clone();
        assert_eq!(renders[2].0, "three");
        assert!(
            renders[2].1 > 0,
            "sound is queued while the last sentence renders"
        );
        wait_for(|| rig.speaker.shared().queued() >= 3 * 2400);
        let played = rig.play_all();
        let gap = (agentsi_voice::tts::SENTENCE_GAP * VOICE_RATE as f32) as usize;
        assert_eq!(played.len(), 3 * 2400 + 2 * gap);
        assert_eq!(played[0], 1.0);
        assert_eq!(played[2400], 0.0);
        assert_eq!(played[2400 + gap], 2.0);
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Done
            }
        );
    }

    #[test]
    fn a_stop_empties_the_queue_and_drops_the_rest_of_the_reply() {
        let mut rig = rig(None, None);
        rig.speaker.speak(1, &lines(1, "one\ntwo\nthree"));
        rig.next_event();
        wait_for(|| rig.renders.lock().unwrap().len() == 2);
        rig.speaker.stop();
        assert_eq!(rig.speaker.shared().queued(), 0);
        let mut buffer = [1.0f32; 64];
        rig.speaker.shared().fill(&mut buffer, 2);
        assert!(buffer.iter().all(|s| *s == 0.0), "silence at once");
        rig.open_gate(10);
        // A job sent before the stop and still waiting is old too.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(rig.speaker.shared().queued(), 0);
        assert_eq!(rig.renders.lock().unwrap().len(), 2, "three never renders");
        // A new reply after the stop plays.
        rig.speaker.speak(2, &lines(2, "four"));
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 2,
                event: SpeechEvent::Playing
            }
        );
    }

    #[test]
    fn two_replies_play_one_after_the_other() {
        let mut rig = rig(None, None);
        rig.open_gate(10);
        rig.speaker.speak(1, &lines(1, "one"));
        rig.speaker.speak(2, &lines(2, "two"));
        let mut seen = Vec::new();
        while seen.len() < 3 {
            seen.push(rig.next_event());
            if rig.speaker.shared().queued() >= 2 * 2400 {
                rig.play_all();
            }
        }
        assert_eq!(
            seen,
            vec![
                Input::Speech {
                    ticket: 1,
                    event: SpeechEvent::Playing
                },
                Input::Speech {
                    ticket: 2,
                    event: SpeechEvent::Playing
                },
                Input::Speech {
                    ticket: 2,
                    event: SpeechEvent::Done
                },
            ]
        );
    }

    #[test]
    fn a_lost_output_device_fails_the_reply_and_drops_its_samples() {
        let mut rig = rig(None, None);
        rig.open_gate(10);
        rig.speaker.speak(1, &lines(1, "one"));
        rig.next_event();
        // The stream reported an error and never asks for samples again.
        rig.speaker.shared().broken.store(true, Ordering::SeqCst);
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Failed(OUTPUT_LOST.into())
            }
        );
        assert_eq!(rig.speaker.shared().queued(), 0);
        rig.speaker.speak(2, &lines(2, "two"));
        rig.next_event();
        wait_for(|| rig.speaker.shared().queued() > 0);
        assert!(
            rig.play_all().iter().all(|s| *s == 2.0),
            "only the new reply plays"
        );
    }

    #[test]
    fn a_failed_sentence_drops_the_queue_and_pauses_the_stream() {
        let mut rig = rig(Some("two"), None);
        rig.speaker.speak(1, &lines(1, "one\ntwo"));
        rig.next_event();
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Failed("cannot say two".into())
            }
        );
        assert_eq!(rig.speaker.shared().queued(), 0);
        wait_for(|| rig.pauses.load(Ordering::SeqCst) == 1);
    }

    #[test]
    fn the_stream_runs_on_for_the_tail_before_done_and_the_pause() {
        let mut rig = rig(None, None);
        rig.speaker.speak(1, &lines(1, "one"));
        rig.next_event();
        rig.play_all();
        let emptied = std::time::Instant::now();
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Done
            }
        );
        assert!(
            emptied.elapsed() >= TAIL - DRAIN_POLL,
            "{:?}",
            emptied.elapsed()
        );
        assert_eq!(rig.pauses.load(Ordering::SeqCst), 0);
        wait_for(|| rig.pauses.load(Ordering::SeqCst) == 1);
        assert!(emptied.elapsed() >= 2 * TAIL - DRAIN_POLL);
    }

    #[test]
    fn a_render_error_is_reported() {
        let mut rig = rig(Some("bad"), None);
        rig.speaker.speak(1, &lines(1, "bad"));
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Failed("cannot say bad".into())
            }
        );
    }

    #[test]
    fn an_engine_that_cannot_open_fails_each_reply() {
        let mut rig = rig(None, Some("espeak-ng is not installed"));
        for ticket in [1, 2] {
            rig.speaker.speak(ticket, &lines(ticket, "one"));
            assert_eq!(
                rig.next_event(),
                Input::Speech {
                    ticket,
                    event: SpeechEvent::Failed("espeak-ng is not installed".into())
                }
            );
        }
    }

    #[test]
    fn effects_map_to_speak_and_stop() {
        let mut rig = rig(None, None);
        rig.speaker.effect(&Effect::StartSpeech {
            ticket: 7,
            speech: lines(7, "one"),
        });
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 7,
                event: SpeechEvent::Playing
            }
        );
        let before = rig.speaker.shared().epoch();
        rig.speaker.effect(&Effect::StopSpeech { error: None });
        assert_eq!(rig.speaker.shared().epoch(), before + 1);
        assert_eq!(rig.speaker.shared().queued(), 0);
    }

    #[test]
    fn the_load_of_the_voice_for_a_reply_is_told_to_the_pill_and_a_loaded_voice_is_not() {
        let mut rig = rig(None, None);
        rig.open_gate(10);
        rig.speaker.speak(1, &lines(1, "one"));
        let mut inputs = Vec::new();
        wait_for(|| {
            while let Ok(LinkEvent::Input(input)) = rig.events.try_recv() {
                inputs.push(input);
            }
            inputs.len() >= 3
        });
        assert_eq!(
            inputs,
            [
                Input::Loading(true),
                Input::Loading(false),
                Input::Speech {
                    ticket: 1,
                    event: SpeechEvent::Playing
                },
            ]
        );
        rig.play_all();
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Done
            }
        );
        rig.speaker.speak(2, &lines(2, "two"));
        let first = loop {
            if let Ok(LinkEvent::Input(input)) = rig.events.try_recv() {
                break input;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(
            first,
            Input::Speech {
                ticket: 2,
                event: SpeechEvent::Playing
            }
        );
    }

    #[test]
    fn a_new_speaker_holds_no_voice_and_the_first_reply_loads_it_and_plays_whole() {
        let mut rig = rig(None, None);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(rig.opens.load(Ordering::SeqCst), 0, "no voice at the start");
        rig.open_gate(10);
        rig.speaker.speak(1, &lines(1, "one\ntwo\nthree"));
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Playing
            }
        );
        wait_for(|| rig.speaker.shared().queued() >= 3 * 2400);
        let played = rig.play_all();
        for n in [1.0, 2.0, 3.0] {
            assert!(played.contains(&n), "sentence {n} plays");
        }
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Done
            }
        );
        assert_eq!(rig.opens.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn with_a_keep_time_of_1_minute_an_unused_voice_drops_and_a_voice_in_use_stays() {
        let clock = FakeClock::new();
        let mut rig = rig_with(None, None, clock.policy(KeepTime::OneMinute));
        rig.speaker.speak(1, &lines(1, "one\ntwo"));
        rig.next_event();
        // Sentence two waits at the gate: the voice is in use while 2 minutes pass.
        wait_for(|| rig.renders.lock().unwrap().len() == 2);
        clock.advance(Duration::from_secs(120));
        rig.speaker.set_keep(KeepTime::OneMinute);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(rig.drops.load(Ordering::SeqCst), 0, "a voice in use stays");
        rig.open_gate(10);
        wait_for(|| rig.speaker.shared().queued() >= 2 * 2400);
        rig.play_all();
        rig.next_event();
        // The reply ended at the new time: 59 s later the voice stays, 61 s later it drops.
        clock.advance(Duration::from_secs(59));
        rig.speaker.set_keep(KeepTime::OneMinute);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(rig.drops.load(Ordering::SeqCst), 0);
        clock.advance(Duration::from_secs(2));
        rig.speaker.set_keep(KeepTime::OneMinute);
        wait_for(|| rig.drops.load(Ordering::SeqCst) == 1);
        // The next reply loads the voice again.
        rig.speaker.speak(2, &lines(2, "three"));
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 2,
                event: SpeechEvent::Playing
            }
        );
        assert_eq!(rig.opens.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_idle_speaker_wakes_only_at_the_drop_time() {
        let clock = FakeClock::new();
        let mut rig = rig_with(None, None, clock.policy(KeepTime::OneMinute));
        rig.open_gate(10);
        rig.speaker.speak(1, &lines(1, "one"));
        rig.next_event();
        rig.play_all();
        rig.next_event();
        // After the tail and the pause, the thread waits for the drop time and reads no clock.
        wait_for(|| rig.pauses.load(Ordering::SeqCst) == 1);
        std::thread::sleep(Duration::from_millis(200));
        let reads = clock.reads();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(clock.reads(), reads, "no wake before the drop time");
        // With no voice loaded, a speaker waits with no limit.
        let idle = rig_with(None, None, clock.policy(KeepTime::OneMinute));
        std::thread::sleep(Duration::from_millis(200));
        let reads = clock.reads();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(clock.reads(), reads);
        assert_eq!(idle.opens.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn always_keeps_the_voice_and_load_at_start_loads_it_at_once() {
        let clock = FakeClock::new();
        let mut rig = rig_with(None, None, clock.policy(KeepTime::Always));
        rig.open_gate(10);
        rig.speaker.speak(1, &lines(1, "one"));
        rig.next_event();
        rig.play_all();
        rig.next_event();
        clock.advance(Duration::from_secs(24 * 3600));
        rig.speaker.set_keep(KeepTime::Always);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(rig.drops.load(Ordering::SeqCst), 0);
        let at_start = rig_with(None, None, clock.policy(KeepTime::Start));
        wait_for(|| at_start.opens.load(Ordering::SeqCst) == 1);
        clock.advance(Duration::from_secs(24 * 3600));
        at_start.speaker.set_keep(KeepTime::Start);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(at_start.drops.load(Ordering::SeqCst), 0);
        assert_eq!(at_start.opens.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn new_voices_reach_a_loaded_voice() {
        let mut rig = rig_with(None, None, Policy::new(KeepTime::Always));
        rig.open_gate(20);
        rig.speaker.speak(1, &thread(1));
        rig.next_event();
        wait_for(|| {
            rig.play(2400);
            rig.reports
                .lock()
                .unwrap()
                .last()
                .is_some_and(|r| r.state == PlayState::Done)
        });
        assert_eq!(rig.opens.load(Ordering::SeqCst), 1);
        rig.speaker.reload_voices();
        wait_for(|| rig.drops.load(Ordering::SeqCst) == 1);
        rig.speaker.speak(2, &thread(2));
        wait_for(|| rig.opens.load(Ordering::SeqCst) == 2);
    }

    #[test]
    fn a_new_keep_time_applies_with_no_restart() {
        let clock = FakeClock::new();
        let rig = rig_with(None, None, clock.policy(KeepTime::FiveMinutes));
        // "Load at start" chosen while the pill runs loads the voice now.
        rig.speaker.set_keep(KeepTime::Start);
        wait_for(|| rig.opens.load(Ordering::SeqCst) == 1);
        clock.advance(Duration::from_secs(120));
        // A keep time of 1 minute, 2 minutes after the last use, drops it at once.
        rig.speaker.set_keep(KeepTime::OneMinute);
        wait_for(|| rig.drops.load(Ordering::SeqCst) == 1);
    }

    impl Rig {
        /// The states so far as `play state part.sentence`.
        fn states(&self) -> Vec<String> {
            let name = |r: &ReportParams| match r.state {
                PlayState::Playing => format!("{} {}.{}", r.play, r.part, r.sentence),
                state => format!("{} {state:?}", r.play),
            };
            self.reports.lock().unwrap().iter().map(name).collect()
        }

        /// Plays `n` samples, as the stream would.
        fn play(&self, n: usize) -> Vec<f32> {
            let mut out = vec![0.0f32; n];
            self.speaker.shared().fill(&mut out, 1);
            out
        }
    }

    /// A thread of three answers with two sentences each.
    fn thread(ticket: u64) -> VoiceSpeakParams {
        let part = |agent: &str, a: &str, b: &str| SpeakPart {
            agent: agent.into(),
            sentences: vec![a.into(), b.into()],
        };
        VoiceSpeakParams {
            parts: vec![
                part("pm", "1", "2"),
                part("dev", "3", "4"),
                part("qa", "5", "6"),
            ],
            language: "es".into(),
            ..lines(ticket, "")
        }
    }

    #[test]
    fn each_sentence_reports_when_it_sounds_and_the_play_ends_once() {
        let mut rig = rig(None, None);
        rig.open_gate(10);
        rig.speaker.speak(1, &thread(1));
        rig.next_event();
        wait_for(|| rig.speaker.shared().queued() >= 6 * 2400);
        assert!(rig.states().is_empty(), "no sound yet");
        rig.play(1);
        assert_eq!(rig.states(), ["p1 0.0"]);
        rig.play_all();
        rig.next_event();
        assert_eq!(
            rig.states(),
            [
                "p1 0.0", "p1 0.1", "p1 1.0", "p1 1.1", "p1 2.0", "p1 2.1", "p1 Done"
            ]
        );
        rig.speaker.stop();
        assert_eq!(rig.states().len(), 7, "a play that ended reports no stop");
        assert!(rig.langs.lock().unwrap().iter().all(|l| *l == Lang::Es));
    }

    #[test]
    fn a_skip_goes_to_the_next_sentence_or_part_and_past_the_end_it_ends_the_play() {
        let mut rig = rig(None, None);
        rig.open_gate(10);
        rig.speaker.speak(1, &thread(1));
        rig.next_event();
        wait_for(|| rig.speaker.shared().queued() >= 6 * 2400);
        assert_eq!(rig.play(10)[9], 1.0);
        let gap = (agentsi_voice::tts::SENTENCE_GAP * VOICE_RATE as f32) as usize;
        rig.speaker.effect(&Effect::SkipSpeech {
            by: SkipBy::Sentence,
        });
        assert_eq!(rig.play(gap + 1)[gap], 2.0);
        rig.speaker.effect(&Effect::SkipSpeech { by: SkipBy::Part });
        assert_eq!(rig.play(gap + 1)[gap], 3.0);
        rig.speaker.effect(&Effect::SkipSpeech { by: SkipBy::Part });
        rig.speaker.effect(&Effect::SkipSpeech { by: SkipBy::Part });
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Done
            }
        );
        assert_eq!(rig.states(), ["p1 0.0", "p1 0.1", "p1 1.0", "p1 Done"]);
    }

    #[test]
    fn a_skipped_sentence_that_waits_for_its_render_never_renders() {
        let mut rig = rig(None, None);
        rig.speaker.speak(1, &thread(1));
        rig.next_event();
        rig.play(10);
        // Sentence 2 renders now. A skip to the next part drops it.
        wait_for(|| rig.renders.lock().unwrap().len() == 2);
        rig.speaker.effect(&Effect::SkipSpeech { by: SkipBy::Part });
        rig.speaker.effect(&Effect::SkipSpeech { by: SkipBy::Part });
        rig.open_gate(10);
        wait_for(|| rig.renders.lock().unwrap().len() == 4);
        wait_for(|| rig.speaker.shared().queued() >= 2 * 2400);
        let texts: Vec<String> = rig
            .renders
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.0.clone())
            .collect();
        assert_eq!(texts, ["1", "2", "5", "6"]);
    }

    #[test]
    fn a_stop_and_a_failure_report_the_end_of_the_play() {
        let mut rig = rig(None, None);
        rig.speaker.speak(1, &lines(1, "one\ntwo"));
        rig.next_event();
        rig.play(10);
        rig.speaker.effect(&Effect::StopSpeech { error: None });
        assert_eq!(rig.states(), ["p1 0.0", "p1 Stopped"]);
        rig.open_gate(10);
        rig.speaker.speak(2, &lines(2, "three"));
        rig.speaker.effect(&Effect::StopSpeech {
            error: Some("late".into()),
        });
        assert_eq!(rig.states()[2..], ["p2 Failed"]);
        assert_eq!(
            rig.reports.lock().unwrap()[2].error.as_deref(),
            Some("late")
        );
        rig.speaker
            .effect(&Effect::RefuseSpeech { play: "p3".into() });
        assert_eq!(rig.states()[3..], ["p3 Stopped"]);
    }

    #[test]
    fn a_reply_that_waits_ends_the_one_before_when_it_starts() {
        let mut rig = rig(None, None);
        rig.open_gate(10);
        rig.speaker.speak(1, &lines(1, "one"));
        rig.speaker.speak(2, &lines(2, "two"));
        rig.next_event();
        rig.next_event();
        rig.play_all();
        rig.next_event();
        assert_eq!(rig.states(), ["p1 0.0", "p1 Done", "p2 0.0", "p2 Done"]);
    }

    #[test]
    fn the_speed_applies_to_the_sound_that_plays() {
        let mut rig = rig(None, None);
        rig.speaker.speak(
            1,
            &VoiceSpeakParams {
                speed: 2.0,
                ..lines(1, "one")
            },
        );
        rig.next_event();
        // One sentence of 2400 samples: at 2x it takes half of them.
        let loud = |out: Vec<f32>| out.iter().filter(|s| **s != 0.0).count();
        let heard = loud(rig.play(2400));
        assert!((1000..1500).contains(&heard), "{heard}");
        rig.next_event();
        rig.open_gate(10);
        rig.speaker.speak(2, &lines(2, "two"));
        rig.next_event();
        rig.play(600);
        rig.speaker.effect(&Effect::SetSpeed(0.75));
        let heard = loud(rig.play(4000));
        assert!(
            (2200..2700).contains(&heard),
            "1800 samples at 0.75x: {heard}"
        );
    }

    #[test]
    fn elevenlabs_speaks_each_sentence_and_a_failure_gives_the_same_sentence_to_the_local_voice() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let a = asked.clone();
        let mut rig = rig_remote(
            None,
            None,
            Policy::new(KeepTime::default()),
            Box::new(move |p, _| {
                a.lock().unwrap().push((p.part, p.sentence));
                Some(match (p.part, p.sentence) {
                    (0, 0) => Ok(vec![0.5; 2400]),
                    _ => Err("no network".into()),
                })
            }),
        );
        rig.open_gate(10);
        let play = VoiceSpeakParams {
            engine: speech_api::Engine::Elevenlabs,
            ..thread(1)
        };
        rig.speaker.speak(1, &play);
        rig.next_event();
        wait_for(|| {
            rig.play(2400);
            rig.states().len() == 7
        });
        assert_eq!(
            *asked.lock().unwrap(),
            [(0, 0), (0, 1)],
            "after a failure, no more tries"
        );
        let texts: Vec<String> = rig
            .renders
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.0.clone())
            .collect();
        assert_eq!(
            texts,
            ["2", "3", "4", "5", "6"],
            "no sentence is lost and none plays twice"
        );
        let engines: Vec<_> = rig.reports.lock().unwrap()[..3]
            .iter()
            .map(|r| r.engine)
            .collect();
        assert_eq!(
            engines,
            [
                speech_api::Engine::Elevenlabs,
                speech_api::Engine::Local,
                speech_api::Engine::Local
            ]
        );
    }

    #[test]
    fn a_lost_device_fails_a_long_play_of_elevenlabs_too() {
        let mut rig = rig_remote(
            None,
            None,
            Policy::new(KeepTime::default()),
            Box::new(|_, _| Some(Ok(vec![0.5; 2400]))),
        );
        let play = VoiceSpeakParams {
            engine: speech_api::Engine::Elevenlabs,
            ..thread(1)
        };
        rig.speaker.speak(1, &play);
        rig.next_event();
        rig.speaker.shared().broken.store(true, Ordering::SeqCst);
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 1,
                event: SpeechEvent::Failed(OUTPUT_LOST.into())
            }
        );
        assert_eq!(rig.states(), ["p1 Failed"]);
    }

    #[test]
    fn a_failure_in_the_first_sentence_starts_the_limit_again() {
        let mut rig = rig_remote(
            None,
            None,
            Policy::new(KeepTime::default()),
            Box::new(|_, _| Some(Err("no network".into()))),
        );
        let play = VoiceSpeakParams {
            engine: speech_api::Engine::Elevenlabs,
            ..lines(1, "one")
        };
        rig.speaker.speak(1, &play);
        assert_eq!(rig.next_event(), Input::StartsAgain);
    }

    #[test]
    fn a_reply_with_no_sound_ends_the_one_before_it_too() {
        let mut rig = rig(None, None);
        rig.open_gate(10);
        rig.speaker.speak(1, &lines(1, "one"));
        rig.speaker.speak(2, &lines(2, ""));
        rig.next_event();
        rig.play_all();
        rig.next_event();
        assert_eq!(rig.states(), ["p1 0.0", "p1 Done", "p2 Done"]);
    }

    #[test]
    fn elevenlabs_is_asked_for_only_a_few_sentences_ahead_and_a_stop_leaves_the_request() {
        let asked = Arc::new(AtomicUsize::new(0));
        let a = asked.clone();
        let mut rig = rig_remote(
            None,
            None,
            Policy::new(KeepTime::default()),
            Box::new(move |p, stopped| {
                a.fetch_add(1, Ordering::SeqCst);
                // The second play hangs, like a slow network.
                if p.play == "p2" {
                    wait_for(stopped);
                    return None;
                }
                Some(Ok(vec![0.5; 2400]))
            }),
        );
        let play = |t| VoiceSpeakParams {
            engine: speech_api::Engine::Elevenlabs,
            ..thread(t)
        };
        rig.speaker.speak(1, &play(1));
        rig.next_event();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(asked.load(Ordering::SeqCst), 2, "one sounds and one waits");
        assert_eq!(
            rig.opens.load(Ordering::SeqCst),
            0,
            "the local model is not loaded"
        );
        rig.speaker.stop();
        rig.speaker.speak(2, &play(2));
        wait_for(|| asked.load(Ordering::SeqCst) == 3);
        rig.speaker.stop();
        rig.speaker.speak(3, &play(3));
        assert_eq!(
            rig.next_event(),
            Input::Speech {
                ticket: 3,
                event: SpeechEvent::Playing
            }
        );
    }

    #[test]
    fn resample_doubles_the_rate_and_keeps_the_shape() {
        let up = resample(&[0.0, 1.0, 0.0], 24_000, 48_000);
        assert_eq!(up.len(), 6);
        assert_eq!(&up[..4], &[0.0, 0.5, 1.0, 0.5]);
        assert_eq!(resample(&[0.3], 24_000, 24_000), vec![0.3]);
        assert!(resample(&[], 24_000, 44_100).is_empty());
    }

    #[test]
    fn fill_writes_each_sample_on_every_channel() {
        let shared = Shared::new(Arc::new(|_| {}), false);
        let sound = |samples: &[f32]| Sound {
            place: (1, 0, 0),
            play: "p1".into(),
            engine: speech_api::Engine::Local,
            samples: samples.to_vec(),
            told: false,
        };
        assert!(shared.push(0, 0, sound(&[0.5, -0.5])));
        let mut out = [0i16; 6];
        shared.fill(&mut out, 2);
        assert_eq!(out[0], out[1]);
        assert!(out[0] > 16_000);
        assert!(out[2] < -16_000);
        assert_eq!(&out[4..], &[0, 0]);
        shared.stop(None);
        assert!(
            !shared.push(0, 0, sound(&[1.0])),
            "an old epoch adds nothing"
        );
    }
}
