//! A screen recorder for development: streams the compositor's own frames
//! to a file or pipe as raw RGBA, for ffmpeg to encode (see
//! scripts/record-demo.sh). Nested mode has no other way to film the
//! desktop: it offers no screen-capture protocol yet.
//!
//! Compiled into development builds only (and release builds made with the
//! `synthetic-input` feature), like synthetic input: a packaged build must
//! never let a program on the IPC socket film the screen.
//!
//! Frames are taken on a fixed timer (`fps`), drawn off-screen with the
//! pointer, read back on the main loop, and written by a worker thread. If
//! the writer falls behind, the main loop waits for it rather than drop a
//! frame, so the video keeps its timing.

use std::{
    io::Write,
    sync::mpsc,
    time::{Duration, Instant},
};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::{
    backend::{CursorFrame, Scene, capture},
    cursor::Cursor,
    state::Meridian,
};

impl Meridian {
    pub fn debug_record(&mut self, path: String, fps: u32, seconds: u32) {
        let fps = fps.clamp(1, 60);
        let interval = Duration::from_secs_f64(1.0 / fps as f64);
        let total = fps as u64 * seconds.clamp(1, 600) as u64;

        // An empty path films nothing: it only sends frame callbacks at
        // `fps`, so apps keep drawing and handling the pointer (GTK handles
        // motion once per frame) while the host hides our window.
        if path.is_empty() {
            let mut ticks = 0u64;
            let pump = self.loop_handle.insert_source(
                Timer::from_duration(interval),
                move |_, _, state| {
                    let output = state.space.outputs().next().cloned();
                    if let Some(output) = output {
                        state.after_frame(&output);
                    }
                    ticks += 1;
                    if ticks >= total {
                        TimeoutAction::Drop
                    } else {
                        TimeoutAction::ToDuration(interval)
                    }
                },
            );
            if pump.is_err() {
                tracing::error!("record: could not start the frame pump");
            }
            return;
        }
        // A few frames of slack; beyond that the main loop never waits.
        let (sender, receiver) = mpsc::sync_channel::<Vec<u8>>(8);

        std::thread::spawn(move || {
            // Opening a FIFO waits here until ffmpeg opens the other end.
            let file = match std::fs::OpenOptions::new().write(true).open(&path) {
                Ok(file) => file,
                Err(err) => {
                    tracing::error!("record: cannot open {path}: {err}");
                    return;
                }
            };
            let mut out = std::io::BufWriter::with_capacity(8 << 20, file);
            let mut written = 0u64;
            for frame in receiver {
                if out.write_all(&frame).is_err() {
                    break;
                }
                written += 1;
            }
            let _ = out.flush();
            tracing::info!("record: {written} frames written to {path}");
        });

        let cursor = Cursor::load();
        let mut taken = 0u64;
        let mut repeated = 0u64;
        let mut last: Option<Vec<u8>> = None;
        let started = Instant::now();
        let timer = Timer::from_duration(interval);
        let inserted = self.loop_handle.insert_source(timer, move |_, _, state| {
            let frame = state.record_frame(&cursor);
            match frame {
                Some((width, height, pixels)) => {
                    if taken == 0 {
                        tracing::info!("record: {width}x{height} at {fps} fps, {total} frames");
                    }
                    last = Some(pixels);
                }
                None => repeated += 1,
            }
            if let Some(pixels) = &last {
                // A full queue means the writer is behind: count it, and
                // keep the timing by sending anyway (this blocks briefly).
                if sender.try_send(pixels.clone()).is_err() {
                    repeated += 1;
                    if sender.send(pixels.clone()).is_err() {
                        return TimeoutAction::Drop;
                    }
                }
            }
            taken += 1;
            if taken >= total {
                tracing::info!(
                    "record: done, {taken} frames in {:.1} s, {repeated} late",
                    started.elapsed().as_secs_f64()
                );
                return TimeoutAction::Drop; // drops `sender`: the writer finishes
            }
            // Aim at the ideal time of the next frame, not "now + interval".
            let next = started + interval * (taken as u32 + 1);
            TimeoutAction::ToInstant(next)
        });
        if inserted.is_err() {
            tracing::error!("record: could not start the frame timer");
        }
    }

    /// One frame of the first monitor, with the pointer drawn in.
    fn record_frame(&mut self, cursor: &Cursor) -> Option<(i32, i32, Vec<u8>)> {
        let output = self.space.outputs().next().cloned()?;
        let location = self
            .seat
            .get_pointer()
            .map(|p| p.current_location())
            .unwrap_or_default();
        let scene = Scene {
            space: &self.space,
            effects: &self.effects,
            focused: self.focused_window(),
            overview: self.overview_scene(),
            snap_preview: self.snap_preview.as_ref(),
            lock: self
                .lock
                .covers_screen()
                .then_some(self.lock.surfaces.as_slice()),
            cursor: Some(CursorFrame {
                status: &self.cursor_status,
                image: cursor,
                location,
            }),
        };
        let frame = match capture(self.backend.renderer(), &output, &scene) {
            Ok(frame) => Some(frame),
            Err(err) => {
                tracing::warn!("record: frame failed: {err:#}");
                None
            }
        };
        // Tell the apps this frame was shown, as a real frame does. Nested,
        // the screen only redraws while the host shows our window; without
        // this, apps stop drawing as soon as it is covered.
        self.after_frame(&output);
        frame
    }
}
