// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! Loads: the game asks for a record by its name (`<kind>/<name>`) and its type, and gets a `LoadId` at once; loader
//! threads read each record and make it (decoded into its type), never on the game's thread, and never block a step.
//! A load shows as done only at `settle`, the step boundary: the app calls it at the start of each step, and it waits
//! (up to a deadline) for every load asked before it. So a load asked during a step is done at the next one, every run,
//! however fast the disk is and in whatever order the loaders finish (the game's rule that files are read at once;
//! RULES 9).
//!
//! The game takes a done load's record once (`take::<T>`), made already: nothing is decoded on its thread. A name with
//! no record, or bytes that are not one, is done with nothing to take. Each request is its own load.
//!
//! A movie's pictures come through a `Stream` instead: a thread of its own reads the pictures one after another from
//! the first, decodes each and holds a few ready ahead of the one the player takes.
//!
//! Records reach the loads through `FromRecord`, the one link to the record format (engine::named).
//!
//! The drawing reads its own records (meshes, skeletons and the 3D scene's pictures, `engine::assets`) through a
//! `Drawing` the app hands the loads: every load the game asks is told to it, and it reads what it will draw of that
//! (the game's: every record made from the same file, game::files `drawn_with_their_files`). The step boundary waits
//! for those with the game's own loads asked before it, so each is on the card at the step that can first take the load,
//! before that step's picture: nothing the game names is drawn before it is read, as the game never draws what its
//! files have not brought.

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The longest `settle` waits for the loaders: a bound for a stuck disk, never the pace (our records are read and
/// made in a step or less: the largest, a movie with its sound, in about 20 ms).
pub const SETTLE_DEADLINE: Duration = Duration::from_secs(20);

/// The pictures a stream holds ready ahead of the one taken (our choice: enough to ride out a slow read, little
/// memory). Not the game's number and not a limit of the original's.
const READ_AHEAD: usize = 16;

/// The loader threads: half of what the machine runs at once, so the records asked in one step are made side by side
/// while the other half is left for the game's thread, the drawing and the sound (our choice; no count of the game's
/// or the original's).
pub fn loaders() -> usize {
    std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1))
}

/// The drawing's own reader (the renderer's, off the game's thread): records by their names (`<kind>/<name>`), each read
/// and put on the card once.
pub trait Drawing {
    /// The game loads record `name`: what the drawing will draw of it is read (a name asked before is not read again;
    /// nothing of it drawn, nothing).
    fn ask(&self, name: &str);

    /// Record `name` made in memory (the bytes of its file, engine::named) is drawn as if read from the records: read
    /// from these bytes in place of a file, and waited for at the step boundary as a load's record is. A name is
    /// lasting: made again, the first stays.
    fn made(&self, name: &str, bytes: Vec<u8>);

    /// Waits (up to `deadline`) until every record asked is on the card; how many were still out when it began.
    fn settle(&self, deadline: Duration) -> usize;

    /// The game reads record `name` for the drawing alone (`Loads::request_drawn`: the farther drawing's chunks): what
    /// the drawing draws of it is read too, and nothing waits for it (it is drawn once it is in). Nothing by default.
    fn ask_drawn(&self, name: &str) {
        let _ = name;
    }
}

/// The step boundary's wait for the drawing's records: how many were still out, and how long it took.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawingWait {
    pub out: usize,
    pub took: Duration,
}

/// A load asked for, numbered from 0 in the order asked (the same every run). A load for the drawing alone
/// (`Loads::request_drawn`) is numbered apart, from `DRAWN` on, so the game's own loads keep their numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LoadId(pub u64);

/// The first number of the loads for the drawing alone.
const DRAWN: u64 = 1 << 63;

/// A record the loads can hand over: the folder of its kind and how it is made from the bytes of its file.
pub trait FromRecord: Sized + Send + 'static {
    /// The kind: the folder its records are named under (`<kind>/<name>`).
    const KIND: &'static str;

    /// The record made from the bytes of its file.
    fn from_bytes(bytes: &[u8]) -> io::Result<Self>;
}

/// The bytes of record `name` (`<kind>/<name>`) under the records folder `dir`: the one place the loads touch the
/// records' files.
fn read_bytes(dir: &Path, name: &str) -> io::Result<Vec<u8>> {
    std::fs::read(crate::named::file_of(dir, name)?)
}

/// Every named record is one the loads can hand over: decoded from its file by field names (engine::named). Its kind
/// is not checked on reading, so a record with no fields (the game's "let go" kind) takes any record.
impl<T: crate::named::Record + Send + 'static> FromRecord for T {
    const KIND: &'static str = <T as crate::named::Record>::KIND;
    fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        crate::named::decode(bytes)
    }
}

/// What a loader brought for a load: its record made, or nothing (no such record, or one that could not be read or
/// made).
type Brought = Option<Box<dyn Any + Send>>;

/// How a loader makes a load's record from the bytes of its file: `make::<T>` for the type it was asked as.
type Make = fn(&[u8]) -> io::Result<Box<dyn Any + Send>>;

/// Record `T` made from the bytes of its file.
fn make<T: FromRecord>(bytes: &[u8]) -> io::Result<Box<dyn Any + Send>> {
    T::from_bytes(bytes).map(|record| Box::new(record) as Box<dyn Any + Send>)
}

/// A load for the loader threads: its id, its name, how its record is made, the kind it is made as, and the folder it
/// is read from when not the records' (`Loads::request_from`).
struct Job {
    id: LoadId,
    name: String,
    make: Make,
    kind: &'static str,
    from: Option<PathBuf>,
}

/// The loads service.
pub struct Loads {
    /// The records folder.
    dir: PathBuf,
    /// The next load's number.
    next: u64,
    /// The loader thread, started by the first request.
    loader: Option<Loader>,
    /// Loads asked and not shown done yet.
    out: BTreeSet<LoadId>,
    /// Loads come back from the loader and not shown done yet (shown at `settle`).
    back: BTreeMap<LoadId, Brought>,
    /// Loads done and not taken.
    done: BTreeMap<LoadId, Brought>,
    /// The names of the loads out, and the names of the loads done with nothing (no record, or one not read or made),
    /// each with how many times: what a check names as missing.
    names: BTreeMap<LoadId, String>,
    unread: BTreeMap<String, u32>,
    /// The drawing's reader (none: nothing is drawn, as in the rules' checks and the tests).
    drawing: Option<Box<dyn Drawing>>,
    /// The last step boundary's wait for the drawing's records.
    drawing_wait: DrawingWait,
    /// The loads for the drawing alone (`request_drawn`): the next one's number (from `DRAWN`), their own loader
    /// thread (so they never hold a load of the game's), those asked and not done yet, and whether a step boundary
    /// waits for them (a check's run, so its pictures are the same every run; the window never does).
    drawn_next: u64,
    drawn_loader: Option<Loader>,
    drawn_out: BTreeSet<LoadId>,
    drawn_waited: bool,
}

struct Loader {
    jobs: Sender<Job>,
    answers: Receiver<(LoadId, Brought)>,
}

impl Loads {
    /// The loads of the records under `dir` (a missing folder holds none: every load is done with nothing).
    pub fn new(dir: &Path) -> Loads {
        Loads {
            dir: dir.to_path_buf(),
            next: 0,
            loader: None,
            out: BTreeSet::new(),
            back: BTreeMap::new(),
            done: BTreeMap::new(),
            names: BTreeMap::new(),
            unread: BTreeMap::new(),
            drawing: None,
            drawing_wait: DrawingWait::default(),
            drawn_next: DRAWN,
            drawn_loader: None,
            drawn_out: BTreeSet::new(),
            drawn_waited: false,
        }
    }

    /// The drawing told of every load from here on.
    pub fn draw_with(&mut self, drawing: Box<dyn Drawing>) {
        self.drawing = Some(drawing);
    }

    /// The last step boundary's wait for the drawing's records (none without a drawing).
    pub fn drawing_wait(&self) -> DrawingWait {
        self.drawing_wait
    }

    /// The records asked for and done with nothing so far (no record, or one not read or made), by name, with how
    /// many times.
    pub fn unread(&self) -> &BTreeMap<String, u32> {
        &self.unread
    }

    /// Asks for record `name` (`<kind>/<name>`), made as a `T` by a loader thread; done at the next `settle`.
    pub fn request<T: FromRecord>(&mut self, name: &str) -> LoadId {
        // What the drawing will draw of it read with it.
        if let Some(drawing) = &self.drawing {
            drawing.ask(name);
        }
        self.ask::<T>(name, None)
    }

    /// Asks for record `name` (`<kind>/<name>`) of the records' kind kept in folder `from` in place of the records' own
    /// (a set of its own beside them: Sound: Original's), as `request`: made as a `T` by a loader thread, numbered
    /// with the game's loads and done at the next `settle`. Nothing of it is drawn, so the drawing is not told.
    pub fn request_from<T: FromRecord>(&mut self, from: &Path, name: &str) -> LoadId {
        self.ask::<T>(name, Some(from.to_path_buf()))
    }

    /// A load of the game's asked: numbered, waited for at the next `settle`, read from `from` or the records.
    fn ask<T: FromRecord>(&mut self, name: &str, from: Option<PathBuf>) -> LoadId {
        let id = LoadId(self.next);
        self.next += 1;
        self.out.insert(id);
        self.names.insert(id, name.to_string());
        let job = Job { id, name: name.to_string(), make: make::<T>, kind: T::KIND, from };
        let sent = self.loader().jobs.send(job);
        if sent.is_err() {
            eprintln!("[loads] the loader thread stopped: {name} done with nothing");
            self.back.insert(id, None);
        }
        id
    }

    /// Asks for record `name` (`<kind>/<name>`) for the drawing alone (the farther drawing's chunks: never one the
    /// game's rules read), made as a `T` by a loader thread of its own: no step boundary waits for it (unless
    /// `wait_for_drawn`), and it is done at the first boundary after it is in. What the drawing draws of it is asked
    /// with it, and nothing waits for that either. The game's own loads keep their numbers.
    pub fn request_drawn<T: FromRecord>(&mut self, name: &str) -> LoadId {
        if let Some(drawing) = &self.drawing {
            drawing.ask_drawn(name);
        }
        let id = LoadId(self.drawn_next);
        self.drawn_next += 1;
        self.drawn_out.insert(id);
        let job = Job { id, name: name.to_string(), make: make::<T>, kind: T::KIND, from: None };
        let dir = &self.dir;
        let loader = self.drawn_loader.get_or_insert_with(|| start_loader(dir, 1, "drawn loader"));
        if loader.jobs.send(job).is_err() {
            eprintln!("[loads] the drawing's loader thread stopped: {name} done with nothing");
            self.drawn_out.remove(&id);
            self.done.insert(id, None);
        }
        id
    }

    /// Every step boundary from now on waits for the loads for the drawing alone asked before it, as for the game's
    /// own (a check's run: its pictures the same every run, however fast the disk is).
    pub fn wait_for_drawn(&mut self) {
        self.drawn_waited = true;
    }

    /// Record `record` made in memory handed to the drawing under `name` (`<kind>/<name>`), as if read from the
    /// records: on the card by the next step boundary (nothing without a drawing).
    pub fn hand_made<T: crate::named::Record>(&mut self, name: &str, mut record: T) {
        let Some(drawing) = &self.drawing else { return };
        match crate::named::encode(&mut record) {
            Ok(bytes) => drawing.made(name, bytes),
            Err(e) => eprintln!("[loads] {name}: made, not written ({e}): not drawn"),
        }
    }

    /// Load `id` is done (shown at a `settle`; a load taken stays done).
    pub fn is_done(&self, id: LoadId) -> bool {
        if id.0 >= DRAWN {
            return id.0 < self.drawn_next && !self.drawn_out.contains(&id);
        }
        id.0 < self.next && !self.out.contains(&id)
    }

    /// The loads asked and not done yet.
    pub fn waiting(&self) -> usize {
        self.out.len()
    }

    /// The record of done load `id`, once (None while not done, when taken already, when there is no record to
    /// take, or when it was asked as another type).
    pub fn take<T: FromRecord>(&mut self, id: LoadId) -> Option<T> {
        let record = self.done.remove(&id)??;
        match record.downcast::<T>() {
            Ok(record) => Some(*record),
            Err(_) => {
                eprintln!("[loads] load {}: asked as another type than {}: nothing taken", id.0, std::any::type_name::<T>());
                None
            }
        }
    }

    /// Done load `id`'s record let go untaken (a load taken or let go stays done).
    pub fn let_go(&mut self, id: LoadId) {
        self.done.remove(&id);
    }

    /// Whether every load asked so far is in, looked at without waiting (the answers that came taken in; what the
    /// drawing reads with them is the drawing's to tell): a window's step waits for it aside (app play.rs `ready`), so
    /// its boundary finds them in.
    pub fn in_now(&mut self) -> bool {
        if let Some(loader) = &self.loader {
            while self.back.len() < self.out.len() {
                let Ok((id, brought)) = loader.answers.try_recv() else { break };
                self.back.insert(id, brought);
            }
        }
        self.back.len() >= self.out.len()
    }

    /// The step boundary: every load asked before it is in (waited for, up to a deadline) and shown done, and what the
    /// drawing read with them is on the card.
    pub fn settle(&mut self) {
        let deadline = Instant::now() + SETTLE_DEADLINE;
        self.settle_loads(deadline);
        self.settle_drawn(deadline);
        self.drawing_wait = match &self.drawing {
            Some(drawing) => {
                let started = Instant::now();
                let out = drawing.settle(deadline.saturating_duration_since(started));
                DrawingWait { out, took: started.elapsed() }
            }
            None => DrawingWait::default(),
        };
    }

    fn settle_loads(&mut self, deadline: Instant) {
        while self.back.len() < self.out.len() {
            let Some(loader) = &self.loader else { break };
            match loader.answers.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok((id, brought)) => {
                    self.back.insert(id, brought);
                }
                Err(RecvTimeoutError::Timeout) => {
                    let late = self.out.len() - self.back.len();
                    eprintln!("[loads] {late} loads not in after {SETTLE_DEADLINE:?}: done at a later step");
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    eprintln!("[loads] the loader thread stopped: the loads out done with nothing");
                    for &id in &self.out {
                        self.back.entry(id).or_insert(None);
                    }
                    break;
                }
            }
        }
        for (id, brought) in std::mem::take(&mut self.back) {
            self.out.remove(&id);
            let name = self.names.remove(&id).unwrap_or_default();
            if brought.is_none() {
                *self.unread.entry(name).or_default() += 1;
            }
            self.done.insert(id, brought);
        }
    }

    /// A stream of the pictures (or any records) named `name_of(0)`, `name_of(1)`, ... of kind `R`, read in order
    /// from the first until a name has no record, each made into a `T` by `make` on the stream's own thread (None:
    /// that one is not shown). It reads ahead of the one taken by a few, never more.
    pub fn stream<R, T, N, M>(&self, name_of: N, make: M) -> Stream<T>
    where
        R: FromRecord,
        T: Send + 'static,
        N: Fn(usize) -> String + Send + 'static,
        M: Fn(R) -> Option<T> + Send + 'static,
    {
        let (ready, taken) = mpsc::sync_channel(READ_AHEAD);
        let dir = self.dir.clone();
        std::thread::Builder::new()
            .name("stream".into())
            .spawn(move || read_stream(&dir, name_of, make, ready))
            .expect("the stream thread starts");
        Stream { ready: taken, next: 0, ended: false }
    }

    /// The loads for the drawing alone that came in, shown done (the game's waited for already): waited for as the
    /// game's are when a check's run asked it (`wait_for_drawn`), else only those in now.
    fn settle_drawn(&mut self, deadline: Instant) {
        let Some(loader) = &self.drawn_loader else { return };
        while !self.drawn_out.is_empty() {
            let answer = if self.drawn_waited {
                match loader.answers.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(answer) => answer,
                    Err(_) => break,
                }
            } else {
                match loader.answers.try_recv() {
                    Ok(answer) => answer,
                    Err(_) => break,
                }
            };
            let (id, brought) = answer;
            self.drawn_out.remove(&id);
            self.done.insert(id, brought);
        }
    }

    fn loader(&mut self) -> &Loader {
        let dir = &self.dir;
        self.loader.get_or_insert_with(|| start_loader(dir, loaders(), "loader"))
    }
}

/// `count` loader threads named `name`, reading the records under `dir`, each job's answer sent back as it is made.
fn start_loader(dir: &Path, count: usize, name: &str) -> Loader {
    let (jobs, inbox) = mpsc::channel::<Job>();
    let inbox = Arc::new(Mutex::new(inbox));
    let (outbox, answers) = mpsc::channel();
    for _ in 0..count {
        let (inbox, outbox, dir) = (inbox.clone(), outbox.clone(), dir.to_path_buf());
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                loop {
                    // The next job (the inbox let go before it is made); none: the loads are gone.
                    let job = inbox.lock().ok().and_then(|jobs| jobs.recv().ok());
                    let Some(job) = job else { return };
                    if outbox.send((job.id, read(&dir, &job))).is_err() {
                        return;
                    }
                }
            })
            .expect("the loader thread starts");
    }
    Loader { jobs, answers }
}

impl fmt::Debug for Loads {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Loads").field("dir", &self.dir).field("next", &self.next).field("waiting", &self.out.len()).finish()
    }
}

/// A load read and made on a loader thread: its record, or nothing (a missing record quietly, any other failure
/// told).
fn read(dir: &Path, job: &Job) -> Brought {
    let bytes = match read_bytes(job.from.as_deref().unwrap_or(dir), &job.name) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("[loads] {}: {e}", job.name);
            return None;
        }
    };
    match (job.make)(&bytes) {
        Ok(record) => Some(record),
        Err(e) => {
            eprintln!("[loads] load {}: not a record of {}: {e}", job.id.0, job.kind);
            None
        }
    }
}

/// The stream's thread: each record in order from the first, until a name has no record or the stream is dropped.
fn read_stream<R, T, N, M>(dir: &Path, name_of: N, make: M, ready: SyncSender<(usize, Option<T>)>)
where
    R: FromRecord,
    N: Fn(usize) -> String,
    M: Fn(R) -> Option<T>,
{
    for place in 0.. {
        let name = format!("{}/{}", R::KIND, name_of(place));
        let bytes = match read_bytes(dir, &name) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(e) => {
                eprintln!("[loads] stream {name}: {e}: the stream ends");
                return;
            }
        };
        let made = match R::from_bytes(&bytes) {
            Ok(record) => make(record),
            Err(e) => {
                eprintln!("[loads] stream {name}: not a record of {}: {e}", R::KIND);
                None
            }
        };
        if ready.send((place, made)).is_err() {
            return;
        }
    }
}

/// Records read ahead in order by a thread of their own; dropped, the thread stops.
pub struct Stream<T> {
    ready: Receiver<(usize, Option<T>)>,
    /// The place of the next one to come.
    next: usize,
    /// No more will come.
    ended: bool,
}

impl<T> Stream<T> {
    /// The one at `at` (its place from 0), those before it let go; waits for it up to `wait` (a bound for a slow disk,
    /// never the pace). None: already passed, past the last, not made, or not come within `wait`.
    pub fn take(&mut self, at: usize, wait: Duration) -> Option<T> {
        let deadline = Instant::now() + wait;
        while !self.ended && self.next <= at {
            match self.ready.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok((place, made)) => {
                    self.next = place + 1;
                    if place == at {
                        return made;
                    }
                }
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => self.ended = true,
            }
        }
        None
    }
}

impl<T> fmt::Debug for Stream<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stream").field("next", &self.next).field("ended", &self.ended).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record of the test's own: its file's bytes as text.
    #[derive(Debug, PartialEq)]
    struct Note(String);

    impl FromRecord for Note {
        const KIND: &'static str = "notes";
        fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
            String::from_utf8(bytes.to_vec()).map(Note).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
        }
    }

    /// Any record, nothing read from it.
    struct Any;

    impl FromRecord for Any {
        const KIND: &'static str = "any";
        fn from_bytes(_: &[u8]) -> io::Result<Self> {
            Ok(Any)
        }
    }

    fn folder(test: &str, notes: &[(&str, &[u8])]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("engine-loads-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(Note::KIND)).unwrap();
        for (name, bytes) in notes {
            std::fs::write(crate::named::file_of(&dir, &format!("{}/{name}", Note::KIND)).unwrap(), bytes).unwrap();
        }
        dir
    }

    /// Asked: numbered in order, not done before the step boundary however long it waits; done at it, taken once.
    #[test]
    fn done_at_the_step_boundary_and_taken_once() {
        let dir = folder("boundary", &[("a", b"first"), ("b", b"second")]);
        let mut loads = Loads::new(&dir);
        let a = loads.request::<Note>("notes/a");
        let b = loads.request::<Note>("notes/b");
        assert_eq!((a, b), (LoadId(0), LoadId(1)));
        std::thread::sleep(Duration::from_millis(30));
        assert!(!loads.is_done(a) && !loads.is_done(b), "not shown before the boundary");
        assert_eq!(loads.waiting(), 2);
        assert!(loads.take::<Note>(a).is_none());
        loads.settle();
        assert!(loads.is_done(a) && loads.is_done(b));
        assert_eq!(loads.waiting(), 0);
        assert_eq!(loads.take::<Note>(b), Some(Note("second".into())));
        assert_eq!(loads.take::<Note>(b), None, "taken once");
        assert!(loads.is_done(b), "a load taken stays done");
        assert_eq!(loads.take::<Note>(a), Some(Note("first".into())));
        assert!(!loads.is_done(LoadId(2)), "never asked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A load for the drawing alone: numbered apart (the game's loads keep 0, 1, ...), never counted as waiting, done at a
    /// boundary once it is in; a check's run (`wait_for_drawn`) waits for it at the next boundary.
    #[test]
    fn a_load_for_the_drawing_alone_is_numbered_apart_and_not_waited_for() {
        let dir = folder("drawn", &[("a", b"first"), ("b", b"second")]);
        let mut loads = Loads::new(&dir);
        let drawn = loads.request_drawn::<Note>("notes/a");
        let game = loads.request::<Note>("notes/b");
        assert_eq!(game, LoadId(0), "the game's own numbers unchanged");
        assert_ne!(drawn, game);
        assert_eq!(loads.waiting(), 1, "only the game's load waited for");
        assert!(!loads.is_done(drawn));
        // Done at the first boundary after it is in (here, given time to come in).
        let mut boundaries = 0;
        while !loads.is_done(drawn) {
            std::thread::sleep(Duration::from_millis(5));
            loads.settle();
            boundaries += 1;
            assert!(boundaries < 400, "never came in");
        }
        assert_eq!(loads.take::<Note>(drawn), Some(Note("first".into())));
        assert_eq!(loads.take::<Note>(game), Some(Note("second".into())));
        // Waited for: done at the very next boundary.
        loads.wait_for_drawn();
        let again = loads.request_drawn::<Note>("notes/b");
        loads.settle();
        assert!(loads.is_done(again));
        assert_eq!(loads.take::<Note>(again), Some(Note("second".into())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record asked from a folder of its own (`request_from`): read from there, not from the records, numbered with
    /// the game's loads and done at the same step boundary.
    #[test]
    fn a_record_from_a_folder_of_its_own() {
        let records = folder("records", &[("a", b"the records' own")]);
        let other = folder("other", &[("a", b"the other folder's")]);
        let mut loads = Loads::new(&records);
        let own = loads.request::<Note>("notes/a");
        let from = loads.request_from::<Note>(&other, "notes/a");
        assert_eq!((own, from), (LoadId(0), LoadId(1)));
        assert!(!loads.is_done(from), "not before the boundary");
        loads.settle();
        assert_eq!(loads.take::<Note>(from), Some(Note("the other folder's".into())));
        assert_eq!(loads.take::<Note>(own), Some(Note("the records' own".into())));
        let missing = loads.request_from::<Note>(&other, "notes/b");
        loads.settle();
        assert!(loads.is_done(missing) && loads.take::<Note>(missing).is_none());
        let _ = std::fs::remove_dir_all(&records);
        let _ = std::fs::remove_dir_all(&other);
    }

    /// A name with no record, a missing folder, or bytes that are not the record: done, nothing to take.
    #[test]
    fn nothing_to_take() {
        let dir = folder("nothing", &[("bad", &[0xff, 0xfe])]);
        let mut loads = Loads::new(&dir);
        let missing = loads.request::<Note>("notes/missing");
        let bad = loads.request::<Note>("notes/bad");
        let bad_again = loads.request::<Any>("notes/bad");
        loads.settle();
        assert!(loads.is_done(missing) && loads.is_done(bad));
        assert_eq!(loads.take::<Note>(missing), None);
        assert_eq!(loads.take::<Note>(bad), None);
        assert!(loads.take::<Any>(bad_again).is_some(), "any record: let go");
        let unread: Vec<(&str, u32)> = loads.unread().iter().map(|(n, &k)| (n.as_str(), k)).collect();
        assert_eq!(unread, [("notes/bad", 1), ("notes/missing", 1)], "each done with nothing, named");

        let mut nowhere = Loads::new(Path::new("/nonexistent"));
        assert_eq!(nowhere.waiting(), 0);
        nowhere.settle();
        let id = nowhere.request::<Note>("notes/a");
        nowhere.settle();
        assert!(nowhere.is_done(id));
        assert_eq!(nowhere.take::<Note>(id), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record is made as the type it was asked as: taken as another, nothing; let go, nothing left to take.
    #[test]
    fn made_as_asked() {
        let dir = folder("asked", &[("a", b"first")]);
        let mut loads = Loads::new(&dir);
        let as_note = loads.request::<Note>("notes/a");
        let let_go = loads.request::<Note>("notes/a");
        loads.settle();
        assert!(loads.take::<Any>(as_note).is_none(), "asked as a note");
        assert_eq!(loads.take::<Note>(as_note), None, "gone once taken");
        loads.let_go(let_go);
        assert!(loads.is_done(let_go), "a load let go stays done");
        assert_eq!(loads.take::<Note>(let_go), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same asks give the same ids and the same steps done, run after run.
    #[test]
    fn the_same_every_run() {
        let notes: Vec<(String, Vec<u8>)> = (0..20).map(|i| (format!("n{i}"), vec![b'x'; 1 << (i % 12)])).collect();
        let refs: Vec<(&str, &[u8])> = notes.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let dir = folder("same", &refs);
        let run = || {
            let mut loads = Loads::new(&dir);
            let mut seen = Vec::new();
            let mut asked = Vec::new();
            for step in 0..8u64 {
                loads.settle();
                let done: Vec<u64> = asked.iter().filter(|&&id| loads.is_done(id)).map(|id: &LoadId| id.0).collect();
                seen.push((step, loads.waiting(), done));
                for i in 0..(step as usize % 4) {
                    asked.push(loads.request::<Note>(&format!("notes/n{}", (step as usize * 3 + i) % 20)));
                }
            }
            seen
        };
        let first = run();
        for _ in 0..3 {
            assert_eq!(run(), first);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stream: in order, made on its thread, those skipped let go, one already passed or past the last gives none.
    #[test]
    fn a_stream_in_order() {
        let pictures: Vec<(String, Vec<u8>)> = (0..40).map(|i| (format!("movie-{i}"), format!("picture {i}").into_bytes())).collect();
        let mut refs: Vec<(&str, &[u8])> = pictures.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        refs.push(("other-0", b"not this movie"));
        let dir = folder("stream", &refs);
        let loads = Loads::new(&dir);
        let mut stream = loads.stream(|place| format!("movie-{place}"), |note: Note| Some(note.0.len()));
        let wait = Duration::from_secs(5);
        assert_eq!(stream.take(0, wait), Some("picture 0".len()));
        assert_eq!(stream.take(1, wait), Some("picture 1".len()));
        assert_eq!(stream.take(30, wait), Some("picture 30".len()), "the ones before let go");
        assert_eq!(stream.take(5, wait), None, "already passed");
        assert_eq!(stream.take(39, wait), Some("picture 39".len()));
        assert_eq!(stream.take(40, wait), None, "past the last");
        assert_eq!(stream.take(41, wait), None);
        assert_eq!(loads.waiting(), 0, "a stream is no load");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stream reads ahead by a few, never the whole movie; one not made is not shown and the stream goes on.
    #[test]
    fn a_stream_reads_ahead_by_a_few() {
        let pictures: Vec<(String, Vec<u8>)> =
            (0..READ_AHEAD * 4).map(|i| (format!("m-{i}"), if i == 2 { vec![0xff] } else { vec![b'p'] })).collect();
        let refs: Vec<(&str, &[u8])> = pictures.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let dir = folder("ahead", &refs);
        let loads = Loads::new(&dir);
        let read = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = read.clone();
        let mut stream = loads.stream(
            |place| format!("m-{place}"),
            move |note: Note| {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Some(note.0)
            },
        );
        let wait = Duration::from_secs(5);
        assert_eq!(stream.take(0, wait).as_deref(), Some("p"));
        std::thread::sleep(Duration::from_millis(100));
        let made = read.load(std::sync::atomic::Ordering::SeqCst);
        assert!(made <= READ_AHEAD + 2, "{made} made ahead");
        assert_eq!(stream.take(2, wait), None, "not a record: not shown");
        assert_eq!(stream.take(3, wait).as_deref(), Some("p"), "the stream goes on");
        drop(stream);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stream that has nothing: every take gives none at once.
    #[test]
    fn an_empty_stream() {
        let loads = Loads::new(Path::new("/nonexistent"));
        let mut stream = loads.stream(|place| format!("none-{place}"), |note: Note| Some(note));
        let start = Instant::now();
        assert_eq!(stream.take(0, Duration::from_secs(5)), None);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    /// A named record written by engine::named comes back through the loads by its kind and name.
    #[test]
    fn a_named_record_comes_back_by_name() {
        use crate::named::{Leaf, Named, Record, Visitor, write_record};
        #[derive(Debug, Default, PartialEq)]
        struct Sign {
            text: String,
            width: i32,
        }
        impl Named for Sign {
            fn visit(&mut self, v: &mut dyn Visitor) {
                v.leaf("text", Leaf::Text(&mut self.text));
                v.leaf("width", Leaf::I32(&mut self.width));
            }
        }
        impl Record for Sign {
            const KIND: &'static str = "signs";
        }
        let dir = folder("named", &[]);
        write_record(&dir, "DOOR", &mut Sign { text: "Locked".into(), width: 48 }).unwrap();
        let mut loads = Loads::new(&dir);
        let id = loads.request::<Sign>("signs/DOOR");
        loads.settle();
        assert_eq!(loads.take::<Sign>(id), Some(Sign { text: "Locked".into(), width: 48 }));
    }
}
