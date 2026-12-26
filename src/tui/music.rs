//! Música de fondo del TUI: descarga la URL a memoria con `ureq` (ya en el
//! proyecto) y la reproduce en su propio hilo con `rodio`, para no bloquear el
//! bucle de dibujo. Comandos: `/music <url>` y `/music stop`.
//!
//! El hilo de audio se crea al arrancar el TUI y termina al soltar el
//! [`Player`]; los avisos vuelven por el canal de mensajes del TUI.

use std::io::Cursor;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};

use crate::tui::state::Msg;

/// Techo de descarga: por encima no es una canción normal.
const MAX_MB: usize = 64;

/// Orden para el hilo de audio.
enum Cmd {
    Play(String),
    Stop,
}

/// Mando del hilo de audio. Al soltarlo, el hilo termina y para la música.
pub struct Player {
    tx: Sender<Cmd>,
}

impl Player {
    /// Arranca el hilo de audio; los avisos van a `status`.
    pub fn new(status: Sender<Msg>) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || audio_loop(rx, status));
        Self { tx }
    }

    /// Pide reproducir una URL (o un fichero local).
    pub fn play(&self, url: &str) -> Result<()> {
        self.tx
            .send(Cmd::Play(url.trim().to_string()))
            .context("el hilo de audio no responde")
    }

    /// Para la música en curso.
    pub fn stop(&self) -> Result<()> {
        self.tx
            .send(Cmd::Stop)
            .context("el hilo de audio no responde")
    }
}

fn audio_loop(rx: Receiver<Cmd>, status: Sender<Msg>) {
    let mut sink: Option<Sink> = None;
    let mut output: Option<(OutputStream, OutputStreamHandle)> = None;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Stop => {
                if let Some(old) = sink.take() {
                    old.stop();
                }
                say(&status, Msg::Info("música: parada".to_string()));
            }
            Cmd::Play(url) => {
                if let Some(old) = sink.take() {
                    old.stop();
                }
                match play(&url, &mut output) {
                    Ok(new) => {
                        sink = Some(new);
                        say(&status, Msg::Info(format!("música: sonando {url}")));
                    }
                    Err(err) => say(&status, Msg::Error(format!("música: {err:#}"))),
                }
            }
        }
    }
}

/// Descarga (si hace falta), abre la salida y encola la canción.
fn play(url: &str, output: &mut Option<(OutputStream, OutputStreamHandle)>) -> Result<Sink> {
    let bytes = read_source(url)?;
    if output.is_none() {
        *output = Some(OutputStream::try_default().context("no hay salida de audio")?);
    }
    let handle = &output
        .as_ref()
        .context("no hay salida de audio")?
        .1;
    let sink = Sink::try_new(handle).context("no se pudo abrir la salida de audio")?;
    let source = Decoder::new(Cursor::new(bytes))
        .context("formato de audio no reconocido (mp3, ogg, flac, wav)")?;
    sink.append(source);
    Ok(sink)
}

/// Bytes de una URL `http(s)` o de un fichero local.
fn read_source(url: &str) -> Result<Vec<u8>> {
    if !url.starts_with("http") {
        if !Path::new(url).exists() {
            bail!("uso: /music <url|fichero> · /music stop");
        }
        return std::fs::read(url).with_context(|| format!("no se pudo leer {url}"));
    }
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut res = agent
        .get(url)
        .call()
        .with_context(|| format!("no se pudo descargar {url}"))?;
    let bytes = res
        .body_mut()
        .read_to_vec()
        .with_context(|| format!("descarga ilegible de {url}"))?;
    if bytes.len() > MAX_MB << 20 {
        bail!("el audio pasa de {MAX_MB} MB");
    }
    Ok(bytes)
}

fn say(status: &Sender<Msg>, msg: Msg) {
    // Si el TUI ya cerró, el receptor no escucha: no hay nada que avisar.
    let _ = status.send(msg);
}
