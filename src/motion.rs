//! A fighter's motions: key frames eased by the game's curves, written as one key a tick.

use crate::archive::lz;
use crate::gltf::{Animation, Glb, position, seconds};
use crate::skeleton::{Pose, Skeleton, euler, rotation, same_side};
use crate::{i16_at, i32_at, u16_at, u32_at, vec3_at, zip3};
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet};

/// The game's easing curves: 128 steps each, 4096 being 1.
pub struct Curves(Vec<Vec<i32>>);

impl Curves {
    /// Six pointers at 0x800ae7ec of ZERO.EXE.
    pub fn parse(exe: &[u8]) -> Result<Curves> {
        // the program is loaded at 0x80010000, after a header of 0x800 bytes
        let file = |address: usize| address.wrapping_sub(0x8001_0000).wrapping_add(0x800);
        let curve = |i: usize| {
            let at = file(u32_at(exe, file(0x800a_e7ec) + i * 4)?);
            (0..128).map(|k| i32_at(exe, at.wrapping_add(k * 4))).collect()
        };
        (0..6).map(curve).collect::<Result<_>>().map(Curves).context("ZERO.EXE's curves")
    }

    /// The weight of the next frame at a tick of a frame, of 4096.
    fn weight(&self, curve: usize, tick: usize, ticks: usize) -> Result<i64> {
        if ticks == 1 {
            return Ok(0);
        }
        let step = (0x80_0000 / ticks * tick) >> 16;
        let w = self.0.get(curve % self.0.len().max(1)).and_then(|c| c.get(step));
        w.map(|&w| w.into()).with_context(|| format!("no step {step} of curve {curve}"))
    }
}

/// The skeletons a motion may be told on: the main one, then those hung from either foot.
pub struct Rig<'a> {
    pub skeletons: [Skeleton; 3],
    pub curves: &'a Curves,
}

/// The longest motion has 528 ticks.
const MAX_TICKS: usize = 20_000;

/// A key frame: each bone's rotation, and its position where the frame has one.
struct Frame {
    curve: usize,
    skeleton: usize,
    ticks: usize,
    bones: Vec<([i16; 3], Option<[i16; 3]>)>,
}

impl Rig<'_> {
    fn frame(&self, b: &[u8], at: usize) -> Result<Frame> {
        let flags = usize::from(u16_at(b, at)?);
        // bit 15: only the root has a position
        let short = flags & 0x8000 != 0;
        let bone = |i: usize| -> Result<_> {
            let at = at + 4 + if short && i > 0 { 6 + i * 6 } else { i * 12 };
            let place = if i == 0 || !short { Some(vec3_at(b, at + 6)?) } else { None };
            Ok((vec3_at(b, at)?, place))
        };
        let [main, ..] = &self.skeletons;
        Ok(Frame {
            curve: flags & 15,
            skeleton: flags >> 4 & 15,
            ticks: u16_at(b, at + 2)?.max(1).into(),
            bones: (0..main.bones().len()).map(bone).collect::<Result<_>>()?,
        })
    }

    /// The main skeleton's pose at each tick of a motion.
    pub fn poses(&self, b: &[u8]) -> Result<Vec<Pose>> {
        let offset = |i: usize| -> Result<usize> { Ok(i16_at(b, i * 2)?.try_into()?) };
        let count = offset(0)? / 2;
        let frames = (0..count).map(|i| self.frame(b, offset(i)?)).collect::<Result<Vec<_>>>()?;
        let [main, ..] = &self.skeletons;
        let mut out = Vec::new();
        for (i, from) in frames.iter().enumerate() {
            // the last frame is only where the one before it leads
            let (to, ticks) = frames.get(i + 1).map_or((from, 1), |to| (to, from.ticks));
            ensure!(out.len() + ticks <= MAX_TICKS, "a motion of over {MAX_TICKS} ticks");
            let on = self.skeletons.get(from.skeleton).context("a motion on an unknown skeleton")?;
            let rest = on.rest()?;
            for tick in 0..ticks {
                let w = self.curves.weight(from.curve, tick, from.ticks)?;
                let mix = |a: [i16; 3], b: [i16; 3]| {
                    zip3(a, b, |a, b| (i64::from(a) + (i64::from(b) - i64::from(a)) * w / 4096) as i32)
                };
                let bones = from.bones.iter().zip(&to.bones).zip(&rest);
                let pose: Pose = bones
                    .map(|((f, t), (_, rest))| {
                        let place = f.1.map_or(*rest, |at| mix(at, t.1.unwrap_or(at)).map(f64::from));
                        (euler(mix(f.0, t.0)), place)
                    })
                    .collect();
                out.push(if from.skeleton == 0 { pose } else { main.adopt(on, &pose)? });
            }
        }
        ensure!(!out.is_empty(), "a motion of no frames");
        Ok(out)
    }

    /// Adds each motion of a bank as the animation `motion_<slot>` of the joints from node `first`.
    pub fn animate(&self, g: &mut Glb, bank: &[u8], first: usize) -> Result<()> {
        let [main, ..] = &self.skeletons;
        ensure!(u32_at(bank, 0)? == main.bones().len(), "the motions are another skeleton's");
        let rest = main.rest()?;
        let slots = u32_at(bank, 8)?.saturating_sub(8) / 4;
        let (mut times, mut done) = (HashMap::new(), HashSet::new());
        for slot in 0..slots {
            let at = u32_at(bank, 8 + slot * 4)?;
            // 0: unused; and several slots may share a motion
            if at == 0 || !done.insert(at) {
                continue;
            }
            let motion = lz(bank.get(at..).context("a motion outside its bank")?)?;
            let poses = self.poses(&motion).with_context(|| format!("motion {slot}"))?;
            let mut keys = |g: &mut Glb, n: usize| {
                *times.entry(n).or_insert_with(|| g.times(&(0..n).map(seconds).collect::<Vec<_>>()))
            };
            let (all, one) = (keys(g, poses.len()), keys(g, 1));
            let mut a = Animation::default();
            for (i, (_, rest)) in rest.iter().enumerate() {
                let node = first + i;
                let track = poses.iter().filter_map(|p| p.get(i));
                let mut turns: Vec<[f32; 4]> = track.clone().map(|(q, _)| rotation(*q)).collect();
                same_side(&mut turns);
                let still = turns.first().copied().filter(|q| turns.iter().all(|t| near(t, q, 3e-5)));
                match still {
                    Some(q) => a.track(one, g.rotations(&[q]), node, "rotation"),
                    None => a.track(all, g.rotations(&turns), node, "rotation"),
                }
                // positions matter for the root, and for parts that leave their joint
                let rest = position(rest.map(|c| c as f32));
                let places: Vec<[f32; 3]> = track.map(|(_, t)| position(t.map(|c| c as f32))).collect();
                if i == 0 || !places.iter().all(|t| near(t, &rest, 0.01)) {
                    a.track(all, g.vec3(&places), node, "translation");
                }
            }
            g.animation(&format!("motion_{slot:03}"), a);
        }
        Ok(())
    }
}

fn near(a: &[f32], b: &[f32], by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}
