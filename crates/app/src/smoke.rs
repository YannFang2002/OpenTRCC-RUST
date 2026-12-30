//! Capture the actual rasterized framebuffer without reading the desktop.
use super::*;
pub(super) struct Smoke {
    dir: PathBuf,
    since: Instant,
}
impl Smoke {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            since: Instant::now(),
        }
    }
}
impl Desktop {
    pub fn capture(&mut self, painter: &paint::Painter) -> anyhow::Result<()> {
        let Some(smoke) = &mut self.smoke else {
            return Ok(());
        };
        let wait_ms = match self.page {
            0 | 3 => 3700,
            2 => 2200,
            _ => 750,
        };
        if smoke.since.elapsed() < Duration::from_millis(wait_ms) {
            return Ok(());
        }
        let bytes: Vec<u8> = painter
            .pixels
            .iter()
            .flat_map(|p| {
                let [b, g, r, a] = p.to_le_bytes();
                [r, g, b, a]
            })
            .collect();
        std::fs::create_dir_all(&smoke.dir)?;
        if self.page == 3 {
            let r = self.client.readings();
            let mut ids = r.descriptors.iter().map(|d| d.id.as_str()).collect::<Vec<_>>();
            ids.sort_unstable();
            ids.dedup();
            let available: Vec<_> = ids
                .iter()
                .copied()
                .filter(|id| r.snapshot.find(id).is_some())
                .collect();
            std::fs::write(
                smoke.dir.join("sensor-ids.json"),
                serde_json::to_vec(&serde_json::json!({
                    "ids":ids, "available":available, "sources":r.sources, "hardware":self.hardware
                }))?,
            )?;
        }
        let [w, h] = painter.size;
        image::save_buffer(
            smoke.dir.join(format!("page-{}.png", self.page)),
            &bytes,
            w as u32,
            h as u32,
            image::ColorType::Rgba8,
        )?;
        smoke.since = Instant::now();
        if self.page + 1 == PAGES.len() {
            self.close();
        } else {
            self.switch(self.page + 1);
        }
        Ok(())
    }
}
