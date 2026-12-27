//! One VT loop for remote SSH channels and local pseudo terminals.
use crate::{Event, Frame, Input, Key, Size, ViewAction, local::Command};
use anyhow::{Result, bail};
use bytes::Bytes;
use nexterm_terminal::{Codec, Terminal};
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, client};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep_until},
};

pub(super) enum Reader {
    Remote(ChannelReadHalf),
    Local(mpsc::Receiver<Result<Bytes>>),
}
impl Reader {
    async fn next(&mut self) -> Result<Option<Bytes>> {
        match self {
            Self::Remote(channel) => loop {
                match channel.wait().await {
                    Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                        return Ok(Some(data));
                    }
                    Some(ChannelMsg::Eof | ChannelMsg::Close) => return Ok(None),
                    None => bail!(i18n::t("SSH 连接意外中断")),
                    _ => continue,
                }
            },
            Self::Local(receiver) => receiver.recv().await.transpose(),
        }
    }
}

pub(super) enum Writer {
    Remote(ChannelWriteHalf<client::Msg>),
    Local(mpsc::Sender<Command>),
}
impl Writer {
    async fn data_bytes(&self, bytes: Vec<u8>) -> Result<()> {
        match self {
            Self::Remote(tx) => tx.data_bytes(bytes).await?,
            Self::Local(tx) => tx
                .send(Command::Input(bytes))
                .await
                .map_err(|_| anyhow::anyhow!(i18n::t("本地终端已关闭")))?,
        }
        Ok(())
    }
    async fn resize(&self, size: Size) -> Result<()> {
        match self {
            Self::Remote(tx) => {
                tx.window_change(size.cols().into(), size.rows().into(), 0, 0)
                    .await?
            }
            Self::Local(tx) => tx
                .send(Command::Resize(size))
                .await
                .map_err(|_| anyhow::anyhow!(i18n::t("本地终端已关闭")))?,
        }
        Ok(())
    }
}

pub(super) struct TerminalIo {
    pub integration: watch::Sender<Option<crate::shell::Signal>>,
    pub encoding: crate::Encoding,
    pub input: mpsc::Receiver<Input>,
    pub sizes: watch::Receiver<Size>,
    pub visible: watch::Receiver<bool>,
    pub frames: watch::Sender<Option<Arc<Frame>>>,
    pub events: mpsc::Sender<Event>,
}

impl TerminalIo {
    pub(super) async fn run(
        mut self,
        mut read: Reader,
        write: Writer,
        prefix: Vec<u8>,
        term: &mut Terminal,
    ) -> Result<()> {
        let (tx, mut rx) = mpsc::channel::<Vec<u8>>(32);
        let writer = async {
            while let Some(bytes) = rx.recv().await {
                write.data_bytes(bytes).await?;
            }
            Ok::<_, anyhow::Error>(())
        };
        tokio::pin!(writer);

        let mut logger: Option<crate::recording::Sink> = None;
        let mut observer: Option<crate::shell::Observer> = None;
        let mut codec = Codec::new(self.encoding);
        let initial = term.feed(&codec.decode(&prefix, false));
        if !initial.is_empty() {
            tx.send(initial).await?;
        }
        let mut dirty = true;
        let mut next_paint = Instant::now();
        let mut next_view = next_paint;
        loop {
            let visible = *self.visible.borrow_and_update();
            if dirty && visible && Instant::now() >= next_paint {
                self.frames.send_replace(Some(Arc::new(term.frame())));
                dirty = false;
                // A key echo and its command result can arrive in separate
                // packets. Let both fit inside a 60 Hz display interval.
                let now = Instant::now();
                next_paint = now + Duration::from_millis(8);
                // A wheel notch every 8 ms can arrive just before the
                // output deadline, delaying alternate positions by a full
                // tick. Allow a changed viewport a shorter, bounded wait.
                next_view = now + Duration::from_millis(6);
            }
            let sync = term.sync_deadline().map(Instant::from_std);
            let bytes = tokio::select! {
                status = &mut writer => return status,
                _ = sleep_until(next_paint), if dirty && visible => continue,
                changed = self.visible.changed() => {
                    if changed.is_err() { return Ok(()); }
                    continue;
                }
                _ = sleep_until(sync.unwrap_or(next_paint)), if sync.is_some() => {
                    dirty = true;
                    term.finish_sync()
                }
                msg = read.next() => match msg? {
                    Some(data) => {
                        dirty = true;
                        let text=codec.decode(&data,false);
                        if let Some(o)=&mut observer{o.feed(&text,&self.integration);}
                        if let Some(log)=&logger && !log.feed(&text){logger=None;}
                        term.feed(&text)
                    }
                    None => {
                        term.feed(&codec.decode(&[], true));
                        term.finish_sync();
                        self.frames.send_replace(Some(Arc::new(term.frame())));
                        return Ok(());
                    }
                },
                changed = self.sizes.changed() => {
                    if changed.is_err() { return Ok(()); }
                    let new_size = *self.sizes.borrow_and_update();
                    term.resize(new_size);
                    write.resize(new_size).await?;
                    dirty = true;
                    continue;
                }
                command = self.input.recv() => {
                    let Some(input) = command else { return Ok(()); };
                    // The PTY owns echo. Painting the unchanged grid for
                    // every key would delay the actual reply by a frame.
                    // The worker can be ahead of the last drawn frame. Check the
                    // live VT state again immediately before encoding the paste.
                    if let Input::Paste { expected, .. } = &input
                        && !term.mode().same_paste_mode(*expected)
                    {
                        let _ = self.events.try_send(Event::PasteCancelled);
                        continue;
                    }
                    if matches!(input, Input::Text(_) | Input::Key { .. } | Input::Paste { .. }) {
                        dirty |= term.bottom();
                        dirty |= term.view(ViewAction::Clear);
                    }
                    match input {
                        Input::Log(sink)=>{logger=Some(sink);continue}
                        Input::Submit(request)=>{
                            let bytes=match request.encode(term.mode(),self.encoding){
                                Ok(bytes)=>bytes,
                                Err(err)=>{let _=request.accepted.send(Err(err));continue}
                            };
                            if let Some(change)=request.change{observer=change.map(crate::shell::Observer::new);}
                            dirty |= term.bottom();
                            dirty |= term.view(ViewAction::Clear);
                            tokio::select! {
                                sent=tx.send(bytes)=>sent?,
                                status=&mut writer=>return status,
                            }
                            let _=request.accepted.send(Ok(()));
                            continue;
                        }
                        Input::View(action) => {
                            if term.view(action) {
                                dirty = true;
                                next_paint = next_view;
                            }
                            continue;
                        }
                        Input::Snapshot(reply) => {
                            let doc = term.snapshot(|| reply.is_closed());
                            let _ = reply.send(doc);
                            continue;
                        }
                        Input::Copy(reply) => {
                            let _ = reply.send(term.selected_text());
                            continue;
                        }
                        Input::Focus(active) if term.mode().focus_reporting => {
                            if active { b"\x1b[I".to_vec() } else { b"\x1b[O".to_vec() }
                        }
                        Input::Focus(_) => continue,
                        Input::Mouse(event) => term.mode().mouse_bytes(event),
                        Input::Text(text) => {
                            let Some(data) = self.encoding.encode(&text) else {
                                let _ = self.events.send(Event::Unrepresentable(self.encoding)).await;
                                continue;
                            };
                            data
                        }
                        Input::Paste { text, .. } => {
                            let bytes = term.mode().paste(&text);
                            let Some(data) = self.encoding.encode(std::str::from_utf8(&bytes)?) else {
                                let _ = self.events.send(Event::Unrepresentable(self.encoding)).await;
                                continue;
                            };
                            data
                        }
                        Input::Key { name, ctrl, alt, shift } => {
                            term.mode().encode(Key { name:&name, ctrl, alt, shift }).unwrap_or_default()
                        }
                    }
                }
            };
            if !bytes.is_empty() {
                // Keep the writer polled even when the bounded queue is full.
                tokio::select! {
                    sent = tx.send(bytes) => sent?,
                    status = &mut writer => return status,
                }
            }
        }
    }
}
