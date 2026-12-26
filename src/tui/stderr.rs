//! Captura del stderr del proceso durante la sesión TUI: se redirige al
//! extremo de escritura de una tubería y un hilo lee líneas que envía como
//! `Msg::Activity`. Al soltar el guard se restaura el descriptor original.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::fd::{FromRawFd, RawFd};
use std::sync::mpsc::Sender;
use std::thread;

use crate::tui::state::Msg;

/// Guard de la redirección: restaurar stderr al soltarlo.
pub struct Capture {
    saved: RawFd,
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: `saved` es un descriptor propio abierto con `dup`.
        unsafe {
            libc::dup2(self.saved, libc::STDERR_FILENO);
            libc::close(self.saved);
        }
    }
}

/// Redirige stderr a una tubería y reenvía cada línea no vacía a `tx`.
/// Devuelve `None` si el sistema no puede crear la tubería.
pub fn capture(tx: Sender<Msg>) -> Option<Capture> {
    let mut fds = [0 as RawFd; 2];
    // SAFETY: `fds` tiene espacio para los dos descriptores de la tubería.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return None;
    }
    let (read_fd, write_fd) = (fds[0], fds[1]);
    // SAFETY: `dup` devuelve un descriptor nuevo o -1.
    let saved = unsafe { libc::dup(libc::STDERR_FILENO) };
    if saved < 0 {
        // SAFETY: ambos descriptores los abrió `pipe` y no se usan.
        unsafe {
            libc::close(read_fd);
            libc::close(write_fd);
        }
        return None;
    }
    // SAFETY: `dup2` redirige stderr al extremo de escritura de la tubería.
    if unsafe { libc::dup2(write_fd, libc::STDERR_FILENO) } < 0 {
        // SAFETY: los descriptores son propios y se cierran una sola vez.
        unsafe {
            libc::close(saved);
            libc::close(read_fd);
            libc::close(write_fd);
        }
        return None;
    }
    // SAFETY: tras `dup2`, stderr ya apunta a la tubería; sobra este descriptor.
    unsafe {
        libc::close(write_fd);
    }
    // SAFETY: `read_fd` es un descriptor propio de la tubería.
    let reader = unsafe { File::from_raw_fd(read_fd) };
    thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            match line {
                Ok(text) if !text.trim().is_empty() => {
                    if tx.send(Msg::Activity(text)).is_err() {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
    Some(Capture { saved })
}
