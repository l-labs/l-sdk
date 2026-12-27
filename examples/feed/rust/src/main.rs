//! A feedhandler in Rust: from source.py to tick.q.
//!   cargo run --release -- [SOURCE [TICK [BATCH]]]
//!   cargo run --release -- 127.0.0.1:6000 127.0.0.1:5010 10000
//! It sends batches of at most BATCH rows, as columns, and goes on by itself
//! when either side comes back. SIGINT or SIGTERM ends it: it then sends what
//! it has, waits for the tickerplant's answer and exits with status 0.
//! ../README.md describes the record and says what is promised.
use l::{Attr, Conn, Ctx, Endpoint, Ipc, Open, Start, Status, Sym, Timestamp};   // the L SDK
use std::io::{ErrorKind, Read, Write};                                          // the source speaks plain TCP
use std::net::{TcpStream, ToSocketAddrs};                                       // HOST:PORT, by name or number
use std::process::ExitCode;                                                     // 0, 1 or 2
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};                         // what a signal handler may touch
use std::time::{Duration, Instant};                                             // pauses and the rate

const REC: usize = 48;                                                          // bytes of a record
const WAIT: Duration = Duration::from_millis(10);                               // how long a row may wait for its batch to fill
const ACK: Duration = Duration::from_millis(250);                               // between two questions to the tickerplant
const SILENCE: Duration = Duration::from_secs(5);                               // the source sends something every second
const SHORT: Duration = Duration::from_millis(100);                             // the first pause between two attempts
const LONG: Duration = Duration::from_secs(5);                                  // and the longest

static STOP: AtomicBool = AtomicBool::new(false);                               // set by a signal, looked at between two steps
extern "C" fn on_signal(_: i32) { STOP.store(true, Relaxed) }                   // nothing else is safe in a signal handler
extern "C" { fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize; }       // the C library's, so that no crate is needed
fn stopped() -> bool { STOP.load(Relaxed) }                                     // the loops end when their present step is done

enum Trouble {                                                                  // why a part of the work ended early
    Source(String),                                                             // connect to the source again
    Tick(l::Error),                                                             // connect to the tickerplant again, or give up if it refused
    Lost(i64),                                                                  // the source no longer has this row: no use in asking again
}                                                                               // a signal is no trouble: the functions return Ok
impl From<l::Error> for Trouble {                                               // so that ? works on every call of L
    fn from(e: l::Error) -> Self { Trouble::Tick(e) }                           // only the tickerplant speaks L
}                                                                               // errors of the source are wrapped by hand
fn source(e: impl ToString) -> Trouble { Trouble::Source(e.to_string()) }       // for map_err and for plain texts

#[derive(Default)]                                                              // empty columns
struct Table {                                                                  // the rows of one table that wait to be sent
    seq: Vec<i64>, time: Vec<Timestamp>, name: Vec<[u8; 7]>,                    // number, time, symbol filled up with zeros
    p: Vec<f64>, q: Vec<f64>, m: Vec<i64>, n: Vec<i64>,                         // two prices, two sizes
}                                                                               // as columns, because L wants them so
impl Table {                                                                    // both tables have the same record
    fn push(&mut self, r: &[u8; REC]) {                                         // one record into the columns
        let long = |at| i64::from_le_bytes(r[at..at + 8].try_into().unwrap());  // 8 bytes, a number or a time
        let int = |at| i32::from_le_bytes(r[at..at + 4].try_into().unwrap());   // 4 bytes, a size
        self.seq.push(long(8));                                                 // checked by the caller
        self.time.push(Timestamp(long(16)));                                    // nanoseconds since 2000-01-01, as L keeps them
        self.name.push(r[1..8].try_into().unwrap());                            // always 7 bytes
        self.p.push(f64::from_bits(long(24) as u64));                           // price or bid
        self.q.push(f64::from_bits(long(32) as u64));                           // ask; 0 in a trade
        self.m.push(int(40).into());                                            // size, or size at the bid; the tables hold longs
        self.n.push(int(44).into());                                            // size at the ask; 0 in a trade
    }                                                                           // the slices above can't fail: r has 48 bytes
    fn clear(&mut self) {                                                       // the memory is kept for the next batch
        self.seq.clear(); self.time.clear(); self.name.clear();                 // what both tables begin with
        self.p.clear(); self.q.clear(); self.m.clear(); self.n.clear();         // prices and sizes
    }                                                                           // len is 0 again
    fn send(&mut self, ctx: &Ctx, to: &mut Conn, name: &str) -> l::Result<()> { // one table's part of a batch
        if self.seq.is_empty() { return Ok(()) }                                // an empty message helps nobody
        let end = |s: &[u8; 7]| s.iter().position(|&b| b == 0).unwrap_or(7);    // length without the zeros
        let sym: Vec<_> = self.name.iter().map(|s| Sym::new(&s[..end(s)]))      // borrows the letters
            .collect();                                                         // L keeps each name once
        let mut cols = vec![ctx.array(&self.seq, Attr::None)?,                  // the order of tick.q's schemas
            ctx.array(&self.time, Attr::None)?, ctx.array(&sym, Attr::None)?,   // each copied into L's own memory
            ctx.array(&self.p, Attr::None)?];                                   // price, or bid
        let two = name == "quote";                                              // a quote has two prices and two sizes
        if two { cols.push(ctx.array(&self.q, Attr::None)?) }                   // ask
        cols.push(ctx.array(&self.m, Attr::None)?);                             // size, or size at the bid
        if two { cols.push(ctx.array(&self.n, Attr::None)?) }                   // size at the ask
        let refs: Vec<_> = cols.iter().map(|c| c.as_ref()).collect();           // list takes borrowed values
        let (name, cols) = (ctx.atom(Sym::new(name.as_bytes()))?,               // the table's name as a symbol
                            ctx.list(&refs)?);                                  // one list of columns
        to.send(".u.upd", &[name.as_ref(), cols.as_ref()])?;                    // no answer; waits only while the socket is full
        self.clear();                                                           // ready for the next batch
        Ok(())                                                                  // every L value is freed here
    }                                                                           // on an error the caller drops the rows and asks for them again
}                                                                               // push and send are all that a table needs

struct Feed {                                                                   // what one run knows
    source: String,                                                             // HOST:PORT
    most: usize,                                                                // rows in a batch, both tables together
    trade: Table,                                                               // waits to be sent
    quote: Table,                                                               // beside it
    taken: i64,                                                                 // last number framed
    sent: i64,                                                                  // last number sent
    acked: i64,                                                                 // last number that has arrived for good
    rows: i64,                                                                  // acknowledged in this run
    base: i64,                                                                  // rows at the last line of output
    asked: Instant,                                                             // the last question
    shown: Instant,                                                             // the last line
    pause: Duration,                                                            // the next one
}                                                                               // one value for the whole program

impl Feed {                                                                     // from the smallest step to the largest
    fn nap(&mut self, side: &str, why: impl std::fmt::Display) {                // between two attempts to connect
        if stopped() { return }                                                 // no further attempt
        println!("feed: {side}: {why}; again in {:.1} s",                       // one line for each attempt
                 self.pause.as_secs_f64());                                     // stdout ends each line at once, also into a file
        let end = Instant::now() + self.pause;                                  // signals must be seen meanwhile
        while !stopped() && Instant::now() < end {                              // so
            std::thread::sleep(Duration::from_millis(20))                       // in small steps
        }                                                                       // a signal ends it early
        self.pause = LONG.min(2 * self.pause);                                  // twice as long next time
    }                                                                           // ack makes it short again

    fn flush(&mut self, ctx: &Ctx, to: &mut Conn) -> l::Result<()> {            // send the batch
        self.trade.send(ctx, to, "trade")?;                                     // the tickerplant cares only for order within a table
        self.quote.send(ctx, to, "quote")?;                                     // so one may go before the other
        self.sent = self.taken;                                                 // both parts are on their way
        Ok(())                                                                  // not yet proof of arrival: that is ack's part
    }                                                                           // on an error sent stays, and the rows are asked for again

    fn ack(&mut self, ctx: &Ctx, to: &mut Conn, upto: i64) -> l::Result<()> {   // ask what has arrived; upto 0 changes nothing
        let last = to.call(".u.ack", &[ctx.atom(upto)?.as_ref()])?              // it is behind every batch, so it answers for them
            .unbox::<i64>()?;                                                   // the number that a restart would go on from
        if upto > 0 { self.rows += last - self.acked }                          // at the start it only tells where to begin
        (self.acked, self.asked) = (last, Instant::now());                      // nothing up to here is ever sent again
        self.pause = SHORT;                                                     // both sides work
        Ok(())                                                                  // every ACK while rows flow
    }                                                                           // Status::REMOTE: a batch was refused

    fn report(&mut self) {                                                      // once a second
        let t = self.shown.elapsed().as_secs_f64();                             // seconds since the last line
        if t < 1.0 { return }                                                   // not after every batch
        println!("feed: {} rows, {:.0} rows/s, last acknowledged {}",           // rows of this run, and the pace
                 self.rows, (self.rows - self.base) as f64 / t, self.acked);    // acknowledged rows only
        (self.base, self.shown) = (self.rows, Instant::now());                  // for the next line
    }                                                                           // also when nothing came

    fn frame(&mut self, ctx: &Ctx, to: &mut Conn, buf: &[u8],                   // whole records into the tables
             fresh: &mut bool) -> Result<(), Trouble> {                         // fresh: no row has come on this connection
        for r in buf.as_chunks::<REC>().0 {                                     // 48 bytes each
            let seq = i64::from_le_bytes(r[8..16].try_into().unwrap());         // the record's number
            let beat = r[0] == b'H';                                            // a heartbeat repeats the last row's number
            if !matches!(r[0], b'T' | b'Q' | b'H') {                            // never guess what it means
                let (row, kind) = (self.taken + 1, r[0]);                       // it may be no letter at all
                let why = format!("row {row} is of unknown kind {kind:#04x}");  // for the line of output
                return Err(source(why))                                         // ask for this row again
            }                                                                   // a trade, a quote or a heartbeat
            if seq != self.taken + i64::from(!beat) {                           // a row is missing, or comes twice
                let why = format!("the numbers jump after row {}", self.taken); // the last good one
                return Err(if *fresh && seq > self.taken {                      // it began later than asked
                    Trouble::Lost(self.taken + 1)                               // the source has lost this row for good
                } else { source(why) })                                         // asking again helps
            }                                                                   // the numbers fit
            *fresh = false;                                                     // this connection has given what was asked for
            if beat { continue }                                                // it carries no row
            self.taken = seq;                                                   // counted before it is sent
            if r[0] == b'T' { self.trade.push(r) } else { self.quote.push(r) }  // there are only two kinds of row
            if self.trade.seq.len() + self.quote.seq.len() == self.most {       // the batch is full
                self.flush(ctx, to)?                                            // nothing is read while this waits
            }                                                                   // a rest stays in the tables
        }                                                                       // the next record
        Ok(())                                                                  // read on
    }                                                                           // whole batches have left

    fn pump(&mut self, ctx: &Ctx, to: &mut Conn) -> Result<(), Trouble> {       // one connection to the source
        let mut from = Err(ErrorKind::AddrNotAvailable.into());                 // no address tried yet
        for at in self.source.to_socket_addrs().map_err(source)? {              // localhost may be ::1 and 127.0.0.1: try each
            if from.is_err() && !stopped() {                                    // until one answers
                from = TcpStream::connect_timeout(&at, LONG / 2)                // 2.5 seconds for a machine that is gone
            }                                                                   // the last error counts
        }                                                                       // a name may have to be looked up
        let mut from: TcpStream = from.map_err(source)?;                        // connected
        from.write_all(&(self.sent + 1).to_le_bytes()).map_err(source)?;        // ask for the first row that the tickerplant lacks
        self.taken = self.sent;                                                 // the row before it
        let (mut buf, mut have) = (vec![0; 1 << 18], 0);                        // read buffer and the bytes in it
        let (mut heard, mut first) = (Instant::now(), Instant::now());          // last bytes from the source; the batch's first row
        let mut fresh = true;                                                   // nothing has come yet
        while !stopped() {                                                      // the normal end is a signal
            let held = self.taken > self.sent;                                  // rows wait for their batch to fill
            if !held { first = Instant::now() }                                 // the clock runs from the first of them
            let ms = if held { 2 } else { 50 };                                 // look at the clock more often while rows wait
            from.set_read_timeout(Some(Duration::from_millis(ms)))              // so that read returns
                .map_err(source)?;                                              // can't fail on a good socket
            let mut done = Ok(());                                              // no trouble so far
            match from.read(&mut buf[have..]) {                                 // never 0 bytes of room: less than one record is left over
                Ok(0) => done = Err(source("closed the connection")),           // an orderly end
                Ok(n) => {                                                      // rows, or a heartbeat
                    (have, heard) = (have + n, Instant::now());                 // the source lives
                    done = self.frame(ctx, to, &buf[..have], &mut fresh);       // sends each full batch
                    buf.copy_within(have - have % REC..have, 0);                // a cut record moves to the front
                    have %= REC;                                                // its length
                }                                                               // a trouble in done waits until good rows are sent
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock              // nothing came in time
                    | ErrorKind::TimedOut | ErrorKind::Interrupted) => {        // or a signal did
                    if heard.elapsed() > SILENCE {                              // not even a heartbeat
                        done = Err(source("silent"))                            // a dead line looks like this
                    }                                                           // quiet for a moment only
                }                                                               // the clocks below still count
                Err(e) => done = Err(source(e)),                                // a broken line
            }                                                                   // whatever it was, the rows in the tables are good
            if let Err(Trouble::Tick(_)) = done { return done }                 // no one to send them to
            if self.taken > self.sent                                           // rows wait
                && (done.is_err() || stopped() || first.elapsed() > WAIT) {     // and it is time
                self.flush(ctx, to)?                                            // a small batch
            }                                                                   // or they wait a little longer
            if self.sent > self.acked && self.asked.elapsed() > ACK {           // there is something to ask about
                self.ack(ctx, to, self.sent)?                                   // at most this much is sent twice after a failure
            }                                                                   // the answer is waited for
            self.report();                                                      // at most once a second
            done?                                                               // now the source's trouble counts
        }                                                                       // a signal came
        Ok(self.flush(ctx, to)?)                                                // send the rest
    }                                                                           // the source's socket closes; bytes on their way are asked for again

    fn session(&mut self, ctx: &Ctx, to: &mut Conn) -> Result<(), Trouble> {    // as long as this tickerplant connection works
        self.trade.clear(); self.quote.clear();                                 // rows from before are asked for again
        self.ack(ctx, to, 0)?;                                                  // it knows best what it has
        self.sent = self.acked;                                                 // go on after that row
        println!("feed: the tickerplant has rows up to {}", self.acked);        // after a restart too
        while !stopped() {                                                      // one turn for each connection to the source
            match self.pump(ctx, to) {                                          // most of the time is spent here
                Err(Trouble::Source(why)) => self.nap("source", why),           // the tickerplant stays connected
                other => other?,                                                // anything else ends the session
            }                                                                   // connect again
        }                                                                       // a signal came
        Ok(self.ack(ctx, to, self.sent)?)                                       // everything that was sent has arrived
    }                                                                           // the caller closes the connection

    fn run(&mut self, host: &str, port: u16) -> Result<bool, Trouble> {         // true: ended with the tickerplant's answer
        let ctx = Ctx::start(Start::Client)?;                                   // one for all connections; no interpreter in this process
        while !stopped() {                                                      // one turn for each connection to the tickerplant
            let host = host.as_bytes();                                         // L takes bytes
            let mut to = Ipc::new(Endpoint::Tcp { host, port });                // L's own protocol
            (to.connect_ms, to.io_ms) = (2000, 5000);                           // don't wait long for a machine that is gone or hangs
            let done = ctx.open(Open::Ipc(to)).map_err(Trouble::from)           // connects and logs in
                .and_then(|mut conn| self.session(&ctx, &mut conn));            // until a signal or trouble
            match done {                                                        // conn is closed by now
                Err(Trouble::Tick(e)) if e.status != Status::REMOTE =>          // gone, or too slow
                    self.nap("tickerplant", e),                                 // then ask it what it has
                other => return other.map(|()| true),                           // stopped, or a refusal: the next try would be the same
            }                                                                   // connect again
        }                                                                       // a signal came while it was away
        Ok(false)                                                               // its log decides where the next start goes on
    }                                                                           // ctx frees everything of L's
}                                                                               // main prints what run returns

fn main() -> ExitCode {                                                         // feed [SOURCE [TICK [BATCH]]]
    let arg = |i, or: &str| std::env::args().nth(i).unwrap_or(or.into());       // the i-th argument or its default
    let (from, tick) = (arg(1, "127.0.0.1:6000"), arg(2, "127.0.0.1:5010"));    // as source.py and tick.q listen
    let tick = tick.rsplit_once(':')                                            // the last colon
        .and_then(|(host, port)| Some((host, port.parse::<u16>().ok()?)));      // L takes them apart
    let most = arg(3, "10000").parse().unwrap_or(0);                            // rows in a batch
    let (Some((host, port)), 1..) = (tick, most) else {                         // all options in one test
        eprintln!("use: feed [SOURCE [TICK [BATCH]]]");                         // nothing was started
        return ExitCode::from(2)                                                // neither done nor failed
    };                                                                          // host borrows from tick's text
    for sig in [2, 15] { unsafe { signal(sig, on_signal); } }                   // SAFETY: the handler only stores a flag; SIGINT and SIGTERM
    let now = Instant::now();                                                   // all clocks start here
    let mut feed = Feed { source: from, most, trade: Table::default(),          // as given
        quote: Table::default(), taken: 0, sent: 0, acked: 0, rows: 0, base: 0, // nothing done yet
        asked: now, shown: now, pause: SHORT };                                 // the first line comes in a second
    let done = feed.run(host, port);                                            // the whole work
    let (acked, rows) = (feed.acked, feed.rows);                                // for the last line
    match &done {                                                               // why it ended
        Ok(true) => {                                                           // nothing is left behind
            print!("feed: stopped; rows up to {acked} have arrived, ");         // where a restart goes on
            println!("{rows} in this run")                                      // for the log
        }                                                                       // the usual end
        Ok(false) => {                                                          // the tickerplant is away
            print!("feed: stopped without an answer; rows after {acked} ");     // its log decides
            println!("are sent again at the next start")                        // nothing is lost
        }                                                                       // perhaps they have arrived
        Err(Trouble::Lost(row)) =>                                              // a person has to know
            println!("feed: the source has no row {row} any more"),             // asking again would not help
        Err(Trouble::Tick(e)) => println!("feed: {e}"),                         // a refused batch or login
        Err(Trouble::Source(why)) => println!("feed: {why}"),                   // session keeps these; for completeness
    }                                                                           // one line in every case
    let good = matches!(done, Ok(true))                                         // all has arrived
        || matches!(done, Ok(false)) && feed.sent <= feed.acked;                // or nothing was under way
    if good { ExitCode::SUCCESS } else { ExitCode::FAILURE }                    // for a supervisor
}                                                                               // every connection is closed
