//! Speech tools for the editor: finding where people talk, transcribing it
//! with a Whisper model ([`crate::transcribe`]), word timings, and guessing
//! who is talking ([`crate::speakers`]).
//!
//! The models are big, so one speech model and the speaker model stay
//! loaded in [`Game`] between uses, and only one heavy job runs at a time
//! (the `heavy` lock).

use super::*;

impl Game {
    pub fn find_lines(&self, clip: &str) -> Result<Vec<Segment>> {
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            bail!("this clip has no sound");
        }
        let dir = self.paths.clip(clip);
        let file = crate::sound::find(&dir, if manifest.separated { "voices" } else { "original" });
        Ok(score::find_speech(&Audio::read(&file)?))
    }

    /// The clip's speech loudness, 100 values a second from 0 to 1, for
    /// drawing on the editor's timeline.
    pub fn waveform(&self, clip: &str) -> Result<Vec<f32>> {
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            return Ok(Vec::new());
        }
        let dir = self.paths.clip(clip);
        let file = crate::sound::find(&dir, if manifest.separated { "voices" } else { "original" });
        let audio = Audio::read(&file)?;
        Ok(audio.envelope(0.0, audio.length()).into_iter().map(|v| (v * 100.0).round() / 100.0).collect())
    }

    pub(super) fn busy(&self, clip: &str) -> bool {
        self.read(|g| g.state.clips.iter().any(|c| c.id == clip && matches!(c.status, ClipStatus::Working { .. })))
    }

    /// Puts words to the clip's speech. `lines` are the editor's lines: those
    /// without text are transcribed as they are, and speech outside every
    /// line becomes new lines. Lines with text are left alone.
    pub async fn transcribe(
        self: &Arc<Self>,
        clip: &str,
        lines: Vec<Line>,
        model: &str,
    ) -> Result<Vec<TranscriptLine>> {
        let model = crate::transcribe::model(model).ok_or_else(|| anyhow!("there is no such speech model"))?;
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            bail!("this clip has no sound");
        }
        if self.busy(clip) {
            bail!("this clip is busy");
        }
        let task = |t: &str, p: f32| ClipStatus::Working { task: t.into(), progress: p };
        self.set_status(clip, task("Waiting to transcribe", 0.0));
        let _turn = self.heavy.lock().await;
        // Whisper hears far better without the music: separate first.
        let result = async {
            let manifest = if manifest.separated {
                manifest
            } else {
                self.separate(clip).await.context("separate the voices before transcribing")?;
                self.manifest(clip).ok_or_else(|| anyhow!("the clip was deleted"))?
            };
            self.run_transcription(clip, &manifest, lines, model).await
        }
        .await;
        self.set_status(clip, ClipStatus::Ready);
        if let Err(e) = &result {
            tracing::warn!("clip {clip}: transcription failed: {e:#}");
        }
        result
    }

    pub(super) async fn run_transcription(
        self: &Arc<Self>,
        clip: &str,
        manifest: &Manifest,
        lines: Vec<Line>,
        model: &'static crate::transcribe::SpeechModel,
    ) -> Result<Vec<TranscriptLine>> {
        self.load_speech_model(clip, model).await?;
        let (source, speech) = self.speech_audio(clip, manifest).await?;
        let (game, id, separated) = (self.clone(), clip.to_string(), manifest.separated);
        tokio::task::spawn_blocking(move || -> Result<Vec<TranscriptLine>> {
            game.set_status(&id, ClipStatus::Working { task: "Transcribing".into(), progress: 0.0 });
            let voices = Audio::read(&source)?;
            let found = score::find_speech(&voices);
            // Grunts, gasps and screams Whisper has no words for.
            let sounds: Vec<Segment> = if separated {
                score::find_sounds(&voices)
                    .into_iter()
                    .filter(|s| {
                        !found
                            .iter()
                            .cloned()
                            .chain(lines.iter().map(Line::span))
                            .any(|o| o.start < s.end && o.end > s.start)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let audio = Audio::read(&speech)?;
            let empty: Vec<&Line> = lines.iter().filter(|l| l.text.trim().is_empty() && l.end > l.start).collect();
            let mut windows: Vec<(Option<String>, crate::transcribe::Window)> = empty
                .iter()
                .map(|l| (Some(l.id.clone()), crate::transcribe::Window { start: l.start, end: l.end, split: false }))
                .collect();
            for s in found {
                if !lines.iter().any(|l| l.start < s.end && l.end > s.start) {
                    windows.push((None, crate::transcribe::Window { start: s.start, end: s.end, split: true }));
                }
            }
            windows.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
            let only: Vec<_> = windows.iter().map(|(_, w)| w.clone()).collect();
            let mut loaded = game.speech.lock().unwrap();
            let (_, transcriber) = loaded.as_mut().ok_or_else(|| anyhow!("the speech model is not loaded"))?;
            let heard = crate::transcribe::transcribe_windows(transcriber, &audio.samples, &only, |p| {
                game.set_status(&id, ClipStatus::Working { task: "Transcribing".into(), progress: p });
            })?;
            let mut out: Vec<TranscriptLine> = Vec::new();
            for ((line, window), heard) in windows.into_iter().zip(heard) {
                if heard.is_empty() && line.is_none() && separated {
                    out.push(sound_line(window.start, window.end));
                }
                out.extend(heard.into_iter().map(|h| TranscriptLine {
                    line: line.clone(),
                    start: h.start,
                    end: h.end,
                    text: h.text,
                }));
            }
            out.extend(sounds.iter().map(|s| sound_line(s.start, s.end)));
            out.sort_by(|a, b| a.start.total_cmp(&b.start));
            Ok(out)
        })
        .await?
    }

    /// Downloads a speech model if needed, and loads it unless it is the
    /// one loaded already.
    pub(super) async fn load_speech_model(
        self: &Arc<Self>,
        clip: &str,
        model: &'static crate::transcribe::SpeechModel,
    ) -> Result<()> {
        let (game, id) = (self.clone(), clip.to_string());
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut loaded = game.speech.lock().unwrap();
            if loaded.as_ref().is_some_and(|(m, _)| m == model.id) {
                return Ok(());
            }
            *loaded = None; // free the old one first
            let models = &game.paths.models;
            if !model.downloaded(models) {
                let task = format!("Downloading the {} speech model", model.name.to_lowercase());
                library::ensure_speech_model(model, models, |p| {
                    game.set_status(&id, ClipStatus::Working { task: task.clone(), progress: p });
                })?;
            }
            game.set_status(&id, ClipStatus::Working { task: "Loading the speech model".into(), progress: 0.0 });
            *loaded = Some((model.id.to_string(), crate::transcribe::Transcriber::load(&model.dir(models))?));
            Ok(())
        })
        .await?
    }

    /// Sorts lines by who speaks them: a voice number for each span.
    pub async fn speakers(self: &Arc<Self>, clip: &str, request: crate::protocol::SpeakersRequest) -> Result<Vec<u32>> {
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            bail!("this clip has no sound");
        }
        if request.spans.len() > 2000 || request.count.is_some_and(|c| c == 0 || c > 50) {
            bail!("too many lines or voices");
        }
        if request.spans.is_empty() {
            return Ok(Vec::new());
        }
        if self.busy(clip) {
            bail!("this clip is busy");
        }
        let _turn = self.heavy.lock().await;
        let (_, speech) = self.speech_audio(clip, &manifest).await?;
        let (game, id) = (self.clone(), clip.to_string());
        let result = tokio::task::spawn_blocking(move || -> Result<Vec<u32>> {
            let mut loaded = game.voiceprints.lock().unwrap();
            if loaded.is_none() {
                let path = game.paths.models.join(crate::speakers::MODEL_FILE);
                if !path.exists() {
                    library::ensure_speaker_model(&path, |p| {
                        game.set_status(
                            &id,
                            ClipStatus::Working { task: "Downloading the speaker model".into(), progress: p },
                        );
                    })?;
                }
                *loaded = Some(crate::speakers::Voiceprints::load(&path)?);
            }
            game.set_status(&id, ClipStatus::Working { task: "Listening for who is talking".into(), progress: 0.5 });
            let audio = Audio::read(&speech)?;
            let spans: Vec<(f64, f64)> = request.spans.iter().map(|s| (s.start, s.end)).collect();
            let voices = loaded.as_mut().unwrap().group(&audio.samples, &spans, request.count.map(|c| c as usize))?;
            Ok(voices.into_iter().map(|v| v as u32).collect())
        })
        .await?;
        self.set_status(clip, ClipStatus::Ready);
        if let Err(e) = &result {
            tracing::warn!("clip {clip}: telling the voices apart failed: {e:#}");
        }
        result
    }

    /// The speech models, and which are downloaded.
    pub fn speech_models(&self) -> Vec<SpeechModelInfo> {
        crate::transcribe::MODELS
            .iter()
            .map(|m| SpeechModelInfo {
                id: m.id.into(),
                name: m.name.into(),
                note: m.note.into(),
                size_mb: m.size_mb,
                downloaded: m.downloaded(&self.paths.models),
                recommended: m.id == crate::transcribe::DEFAULT_MODEL,
            })
            .collect()
    }

    /// The clip's voices (or sound) as 16 kHz mono for the speech model,
    /// made once. Returns the source and the 16 kHz file.
    pub(super) async fn speech_audio(&self, clip: &str, manifest: &Manifest) -> Result<(PathBuf, PathBuf)> {
        let dir = self.paths.clip(clip);
        let name = if manifest.separated { "voices" } else { "original" };
        let (source, speech) = (crate::sound::find(&dir, name), dir.join(format!("speech-{name}.flac")));
        if !speech.exists() {
            let part = dir.join(format!("speech-{name}.part.flac"));
            media::speech_flac(&source, &part).await?;
            std::fs::rename(&part, &speech)?;
        }
        Ok((source, speech))
    }

    /// When each word of `text` is spoken between `start` and `end` in the
    /// clip, so a line can be split at a word.
    pub async fn word_times(
        self: &Arc<Self>,
        clip: &str,
        start: f64,
        end: f64,
        text: String,
        model: &str,
    ) -> Result<Vec<crate::transcribe::Word>> {
        let model = crate::transcribe::model(model).ok_or_else(|| anyhow!("there is no such speech model"))?;
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            bail!("this clip has no sound");
        }
        if !(start.is_finite() && end.is_finite() && end > start) || end - start > 29.0 {
            bail!("lines must be under 29 seconds to time their words");
        }
        if self.busy(clip) {
            bail!("this clip is busy");
        }
        let _turn = self.heavy.lock().await;
        self.load_speech_model(clip, model).await?;
        self.set_status(clip, ClipStatus::Ready);
        let (_, speech) = self.speech_audio(clip, &manifest).await?;
        let game = self.clone();
        tokio::task::spawn_blocking(move || {
            let audio = Audio::read(&speech)?;
            // A little room either side, as a line's edges are rough.
            let from = (start - 0.3).max(0.0);
            let rate = audio.rate as f64;
            let a = ((from * rate) as usize).min(audio.samples.len());
            let b = (((end + 0.3) * rate) as usize).clamp(a, audio.samples.len());
            let mut loaded = game.speech.lock().unwrap();
            let (_, transcriber) = loaded.as_mut().ok_or_else(|| anyhow!("the speech model is not loaded"))?;
            let words = transcriber.word_times(&audio.samples[a..b], &text)?;
            let round = |t: f64| (t * 100.0).round() / 100.0;
            Ok(words
                .into_iter()
                .map(|w| crate::transcribe::Word {
                    start: round((from + w.start).clamp(start - 0.3, end)),
                    end: round((from + w.end).clamp(start - 0.3, end + 0.3)),
                    ..w
                })
                .collect())
        })
        .await?
    }
}
