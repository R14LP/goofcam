//! Keep the encoder reference moving even while the decoder is frozen.
use super::{BGRA, HEIGHT, Ps, Renderer, Result, Texture, WIDTH};

pub(super) struct History {
    previous: Texture,
    decoded: Texture,
    packet: Option<(Texture, Texture)>,
}

impl Renderer {
    pub fn set_mosh(&mut self, stretch: bool, glide: bool, freeze: bool) {
        self.switches = [stretch, glide, freeze];
    }

    pub fn clean_mosh(&mut self) {
        self.history = None;
    }

    pub(super) fn mosh(&mut self, repeats: u8, opacity: f32) -> Result<()> {
        let gpu = &self.gpu;
        let input = &self.frames[self.current];
        let Some(history) = &mut self.history else {
            let previous = gpu.target(WIDTH, HEIGHT, BGRA)?;
            let decoded = gpu.target(WIDTH, HEIGHT, BGRA)?;
            let ctx = gpu.lock();
            ctx.copy(&previous, input);
            ctx.copy(&decoded, input);
            self.history = Some(History { previous, decoded, packet: None });
            return Ok(());
        };

        let [stretch, glide, freeze] = self.switches;
        if freeze {
            let next = 1 - self.current;
            let ctx = gpu.lock();
            ctx.copy(&history.previous, input);
            ctx.pass(&self.frames[next], Ps::mosh_break, &[&history.decoded, input], &[[opacity, 0.0, 0.0, 0.0]])?;
            self.current = next;
            return Ok(());
        }

        // A Glide preset needs one pair of real frames to prime its replay.
        let replay = glide && history.packet.is_some();
        if history.packet.is_none() {
            history.packet = Some((gpu.target(WIDTH / 8, HEIGHT / 8, BGRA)?, gpu.target(WIDTH, HEIGHT, BGRA)?));
        }
        let (flow, delta) = history.packet.as_ref().unwrap();
        let ctx = gpu.lock();
        if !replay {
            ctx.pass(flow, Ps::mosh_flow, &[input, &history.previous], &[])?;
            ctx.pass(delta, Ps::mosh_delta, &[input, &history.previous, flow], &[])?;
        }
        ctx.copy(&history.previous, input);
        // Reuse the layer ping-pong targets. Later layers must never modify the reference.
        let count = if stretch && !replay { repeats } else { 1 };
        let mut source = &history.decoded;
        for _ in 0..count {
            self.current = 1 - self.current;
            let output = &self.frames[self.current];
            ctx.pass(output, Ps::mosh_apply, &[source, flow, delta], &[])?;
            source = output;
        }
        ctx.copy(&history.decoded, source);
        Ok(())
    }
}
