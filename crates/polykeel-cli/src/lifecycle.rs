//! One input reader, one protocol writer and one serial owner of the warm session.
use crate::{Error, Result, serve};
use polykeel_engine::Session;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{self, BufRead, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

struct Call {
    id: Value,
    method: String,
    params: Value,
}
enum Event {
    Line(Vec<u8>),
    Eof,
    Done(Result<Value>, Value),
}

fn read_lines(tx: mpsc::Sender<Event>, stop: Arc<AtomicBool>) {
    let mut input = io::stdin().lock();
    while !stop.load(Ordering::Acquire) {
        let mut line = Vec::new();
        // read_until preserves split UTF-8 and does not execute an unterminated last line.
        if input.read_until(b'\n', &mut line).is_err() || !line.ends_with(b"\n") {
            break;
        }
        if stop.load(Ordering::Acquire) || tx.send(Event::Line(line)).is_err() {
            return;
        }
    }
    let _ = tx.send(Event::Eof);
}

fn stop_reader(reader: thread::JoinHandle<()>) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::IO::CancelSynchronousIo;
        // A read may begin just after the stop flag was checked. Cancellation is
        // only a request, so retry until the reader has actually exited.
        let start = Instant::now();
        while !reader.is_finished() && start.elapsed() < Duration::from_millis(800) {
            // SAFETY: this JoinHandle owns the live OS thread handle.
            unsafe {
                CancelSynchronousIo(reader.as_raw_handle());
            }
            // An idle pipe normally unwinds on the first cancellation. Avoid
            // a fixed timer tick on every successful session close.
            if start.elapsed() < Duration::from_micros(200) {
                thread::yield_now();
            } else {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
    if reader.is_finished() {
        let _ = reader.join();
    }
}

fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

fn reply(out: &mut impl Write, id: &Value, result: Result<Value>) -> io::Result<()> {
    let mut msg = json!({"jsonrpc":"2.0","id":id});
    match result {
        Ok(v) => msg["result"] = v,
        Err(e) => msg["error"] = json!(e),
    }
    let mut line = serde_json::to_vec(&msg)?;
    line.push(b'\n');
    out.write_all(&line)?;
    out.flush()
}

#[derive(Default)]
struct Supervisor {
    negotiated: bool,
    active: Option<(Value, String)>,
    cancelled: bool,
    queue: VecDeque<Call>,
    completed: VecDeque<Value>,
    status: Value,
}
impl Supervisor {
    fn remember(&mut self, id: Value) {
        if self.completed.len() >= 256 {
            self.completed.pop_front();
        }
        self.completed.push_back(id);
    }

    fn cancel(&mut self, target: &Value, out: &mut impl Write) -> io::Result<&'static str> {
        if let Some(i) = self.queue.iter().position(|call| &call.id == target) {
            self.queue.remove(i);
            reply(out, target, Err(Error::new(-32800, "request cancelled")))?;
            self.remember(target.clone());
            return Ok("accepted");
        }
        if let Some((id, method)) = &self.active
            && id == target
        {
            // Session exposes synchronous operations. Never claim that an
            // in-flight commit or file publication has been rolled back.
            if matches!(method.as_str(), "build" | "query" | "check") {
                self.cancelled = true;
                return Ok("accepted");
            }
            return Ok("running");
        }
        Ok(if self.completed.contains(target) {
            "completed"
        } else {
            "unknown"
        })
    }

    fn line(&mut self, bytes: &[u8], out: &mut impl Write) -> io::Result<bool> {
        let mut msg: Value = match serde_json::from_slice(bytes) {
            Ok(msg) => msg,
            Err(e) => {
                reply(out, &Value::Null, Err(Error::new(-32700, e)))?;
                return Ok(false);
            }
        };
        let id = msg
            .get("id")
            .filter(|v| valid_id(v))
            .cloned()
            .unwrap_or(Value::Null);
        let method = msg["method"].as_str().unwrap_or_default().to_owned();
        if msg["jsonrpc"] != "2.0" || method.is_empty() || id.is_null() {
            reply(out, &id, Err(Error::new(-32600, "invalid request")))?;
            return Ok(false);
        }
        if method == "load"
            && msg["params"]["asset"].is_object()
            && let Err(e) = polykeel_engine::asset::exact_coordinates(
                bytes,
                &["params", "asset"],
                &mut msg["params"]["asset"],
            )
        {
            reply(out, &id, Err(Error::params(e.to_string())))?;
            return Ok(false);
        }
        let params = msg
            .as_object_mut()
            .unwrap()
            .remove("params")
            .unwrap_or_else(|| json!({}));
        if self.active.as_ref().is_some_and(|(a, _)| *a == id)
            || self.queue.iter().any(|q| q.id == id)
        {
            reply(out, &id, Err(Error::new(-32600, "duplicate active id")))?;
            return Ok(false);
        }
        let fail = |out: &mut _, e| reply(out, &id, Err(e)).map(|()| false);
        if !params.is_object() {
            return fail(out, Error::params("expected object params"));
        }
        if !serve::METHODS.contains(&method.as_str()) {
            return fail(out, Error::new(-32601, "method not found"));
        }
        if method == "describe" {
            if let Err(e) = serve::negotiate(&params, !self.negotiated) {
                return fail(out, e);
            }
            self.negotiated = true;
        } else if !self.negotiated {
            return fail(out, Error::new(-32002, "negotiate describe v1 first"));
        }
        if method == "cancel" {
            let target = &params["request_id"];
            if !valid_id(target) || target == &id {
                return fail(out, Error::params("expected a different request_id"));
            }
            let state = self.cancel(target, out)?;
            reply(
                out,
                &id,
                Ok(json!({"request_id":target,"status":state,"cancelled":state=="accepted"})),
            )?;
            self.remember(id);
            return Ok(true);
        }
        if method == "status"
            && params.as_object().is_some_and(|p| p.is_empty())
            && let Some((active, _)) = &self.active
        {
            let mut status = self.status.clone();
            status["active_request_id"] = active.clone();
            status["queued"] = json!(self.queue.len());
            reply(out, &id, Ok(status))?;
            self.remember(id);
        } else {
            self.queue.push_back(Call { id, method, params });
        }
        Ok(true)
    }

    fn pump(
        &mut self,
        rx: mpsc::Receiver<Event>,
        mut submit: impl FnMut(Call) -> io::Result<Option<Result<Value>>>,
        idle: Duration,
    ) -> io::Result<()> {
        let mut out = io::stdout().lock();
        let mut eof = false;
        let mut last = Instant::now();
        loop {
            let mut ready = None;
            if self.active.is_none() {
                if let Some(call) = self.queue.pop_front() {
                    self.active = Some((call.id.clone(), call.method.clone()));
                    if let Some(result) = submit(call)? {
                        ready = Some(Event::Done(result, Value::Null));
                    }
                } else if eof {
                    break;
                }
            }
            let event = if ready.is_some() {
                ready
            } else if self.active.is_some() {
                rx.recv().ok()
            } else {
                rx.recv_timeout(idle.saturating_sub(last.elapsed())).ok()
            };
            match event {
                Some(Event::Line(line)) => {
                    if self.line(&line, &mut out)? {
                        last = Instant::now();
                    }
                }
                Some(Event::Done(mut result, status)) => {
                    self.status = status;
                    let (id, method) = self.active.take().unwrap();
                    if std::mem::take(&mut self.cancelled) {
                        result = Err(Error::new(-32800, "request cancelled"));
                    }
                    let closing =
                        method == "close" && result.as_ref().is_ok_and(|v| v["scope"] == "session");
                    reply(&mut out, &id, result)?;
                    if closing {
                        break;
                    }
                    self.remember(id);
                    last = Instant::now();
                }
                Some(Event::Eof) => eof = true,
                None => break,
            }
        }
        Ok(())
    }
}

pub fn run(idle_secs: u64, dir: PathBuf, sequential: bool) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let incoming = tx.clone();
    let reader = thread::Builder::new()
        .name("input".into())
        .spawn(move || read_lines(incoming, flag))?;
    let idle = Duration::from_secs(idle_secs);
    let worker = thread::Builder::new()
        .name("session".into())
        .stack_size(8 * 1024 * 1024);
    let failed = |_| Error::new(-32603, "session worker failed");
    let result = if sequential {
        // Synchronous SDK callers submit exactly one request at a time. Keep
        // the same framing, validation, EOF and idle rules, but avoid two
        // cross-thread handoffs and a full status snapshot after each call.
        drop(tx);
        worker
            .spawn(move || {
                let mut session = Session::new();
                Supervisor::default().pump(
                    rx,
                    |call| {
                        Ok(Some(serve::execute(
                            &mut session,
                            &call.method,
                            call.params,
                            &dir,
                        )))
                    },
                    idle,
                )
            })?
            .join()
            .map_err(failed)?
    } else {
        let (jobs, work) = mpsc::channel::<Call>();
        let mut supervisor = Supervisor {
            status: json!(Session::new().status()),
            ..Default::default()
        };
        let owner = worker.spawn(move || {
            let mut session = Session::new();
            for call in work {
                let result = serve::execute(&mut session, &call.method, call.params, &dir);
                if tx
                    .send(Event::Done(result, json!(session.status())))
                    .is_err()
                {
                    break;
                }
            }
        })?;
        let result = supervisor.pump(
            rx,
            move |call| {
                jobs.send(call)
                    .map_err(|_| io::Error::other("session stopped"))?;
                Ok(None)
            },
            idle,
        );
        owner.join().map_err(failed)?;
        result
    };
    stop.store(true, Ordering::Release);
    stop_reader(reader);
    match result {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(e.into()),
    }
}
