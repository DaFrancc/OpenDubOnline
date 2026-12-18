//! Mixing a dub: every take laid over the clip's backing track (or the
//! original sound, with the original voices ducked under the takes) into the
//! dub's `mix.m4a`, then on to the watch phase.

use super::*;

impl Game {
    pub(super) fn start_mix(self: &Arc<Self>) -> Reply {
        self.update(|g| {
            if g.state.dub.is_none() {
                return Err("choose a dub first".to_string());
            }
            if g.state.phase == Phase::Mixing {
                return Err("already mixing".to_string());
            }
            g.state.phase = Phase::Mixing;
            g.state.notice = None;
            Ok(())
        })?;
        let game = self.clone();
        tokio::spawn(async move {
            match game.mix().await {
                Ok(()) => game.update(|g| {
                    g.state.phase = Phase::Watching;
                    g.state.mix_revision += 1;
                    g.state.playback = Playback { playing: false, position: 0.0, at: now_ms() };
                    // The dub list shows it can be watched now.
                    let dub = g.state.dub.clone();
                    if let Some(d) = g.state.dubs.iter_mut().find(|d| Some(&d.id) == dub.as_ref()) {
                        d.mixed = true;
                    }
                }),
                Err(e) => {
                    tracing::warn!("mixing failed: {e:#}");
                    game.update(|g| {
                        g.state.phase = Phase::Recording;
                        g.state.notice = Some(format!("Mixing failed: {e:#}"));
                    })
                }
            }
        });
        Ok(())
    }

    pub(super) async fn mix(&self) -> Result<()> {
        let (clip, manifest) = self.current_clip().ok_or_else(|| anyhow!("no clip is chosen"))?;
        let (metas, dub) = self.read(|g| (g.takes.clone(), g.state.dub.clone()));
        let dub = dub.ok_or_else(|| anyhow!("no dub is chosen"))?;
        let session = self.paths.dub(&clip, &dub);
        let dir = self.paths.takes(&clip, &dub);
        // Nothing changed since the last mix: watch it as it is.
        let mixed = modified(&session.join("mix.m4a"));
        let newest = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| modified(&e.path()))
            .chain(modified(&self.paths.clip(&clip).join("manifest.json")))
            .max();
        if mixed.is_some() && (newest.is_none() || mixed >= newest) && dir.is_dir() {
            return Ok(());
        }
        let takes: Vec<media::MixTake> = manifest
            .lines
            .iter()
            .filter_map(|line| {
                let meta = metas.get(&line.id)?;
                Some(media::MixTake {
                    line,
                    file: crate::layout::take_sound(&dir, &line.id)?,
                    start: meta.start,
                    length: meta.length,
                    gain: meta.gain,
                })
            })
            .collect();
        std::fs::create_dir_all(&session)?;
        let part = session.join("mix.part.m4a");
        media::mix(&self.paths.clip(&clip), &manifest, &takes, &part).await?;
        std::fs::rename(&part, session.join("mix.m4a"))?;
        Ok(())
    }
}
