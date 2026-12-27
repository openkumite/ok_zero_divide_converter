//! Skeletons, and the rotations their motions are made of.

use crate::gltf::{Glb, position, set};
use crate::{i32_at, u32_at, zip3};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::collections::HashMap;

/// A rotation: x, y, z, w.
pub type Quat = [f64; 4];
pub type Vec3 = [f64; 3];

/// Each bone's rotation and position, in its parent's space or the character's.
pub type Pose = Vec<(Quat, Vec3)>;

pub(crate) fn mul([ax, ay, az, aw]: Quat, [bx, by, bz, bw]: Quat) -> Quat {
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn inverse([x, y, z, w]: Quat) -> Quat {
    [-x, -y, -z, w]
}

pub(crate) fn rotate(q: Quat, [x, y, z]: Vec3) -> Vec3 {
    let [x, y, z, _] = mul(mul(q, [x, y, z, 0.0]), inverse(q));
    [x, y, z]
}

pub(crate) fn add(a: Vec3, b: Vec3) -> Vec3 {
    zip3(a, b, |a, b| a + b)
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    zip3(a, b, |a, b| a - b)
}

/// The console's rotation, 4096 a full turn: the matrix Rx * Ry * Rz.
pub fn euler(turn: [i32; 3]) -> Quat {
    let [(sx, cx), (sy, cy), (sz, cz)] = turn.map(|a| libm::sincos(f64::from(a) * std::f64::consts::PI / 4096.0));
    mul(mul([sx, 0.0, 0.0, cx], [0.0, sy, 0.0, cy]), [0.0, 0.0, sz, cz])
}

/// The same rotation in glTF's axes.
pub fn rotation([x, y, z, w]: Quat) -> [f32; 4] {
    [x as f32, -y as f32, -z as f32, w as f32]
}

/// Keeps neighbouring keys on the same side, so that players interpolate the short way.
pub fn same_side(keys: &mut [[f32; 4]]) {
    let mut last = [0.0; 4];
    for q in keys {
        if q.iter().zip(last).map(|(a, b)| a * b).sum::<f32>() < 0.0 {
            *q = q.map(|c| -c);
        }
        last = *q;
    }
}

#[derive(Clone, Debug)]
pub struct Bone {
    pub id: usize,
    pub parent: usize,
    /// the TMD object it carries
    pub object: usize,
    /// in the character's space
    pub rest: Vec3,
}

/// The bones, the root first; each has a parent among them (the root itself).
pub struct Skeleton(Vec<Bone>);

impl Skeleton {
    /// Records of eight i32 (0, bone, parent, object, x, y, z, 0), up to one that starts with -1.
    pub fn parse(b: &[u8]) -> Result<Skeleton> {
        let mut bones = Vec::new();
        for at in (0..).step_by(32) {
            if i32_at(b, at)? == -1 {
                break;
            }
            let field = |i: usize| u32_at(b, at + i * 4);
            let axis = |i: usize| i32_at(b, at + i * 4).map(f64::from);
            bones.push(Bone {
                id: field(1)?,
                parent: field(2)?,
                object: field(3)?,
                rest: [axis(4)?, axis(5)?, axis(6)?],
            });
        }
        Skeleton::new(bones)
    }

    fn new(bones: Vec<Bone>) -> Result<Skeleton> {
        ensure!((1..256).contains(&bones.len()), "a skeleton of {} bones", bones.len());
        let s = Skeleton(bones);
        s.world(&s.rest()?)?;
        Ok(s)
    }

    pub fn bones(&self) -> &[Bone] {
        &self.0
    }

    pub fn find(&self, id: usize) -> Result<&Bone> {
        self.0.iter().find(|b| b.id == id).with_context(|| format!("the skeleton has no bone {id}"))
    }

    /// Each bone's position from its parent (the root's: the character's) at rest.
    pub fn rest(&self) -> Result<Pose> {
        let offset = |(i, b): (usize, &Bone)| {
            let from = if i == 0 { [0.0; 3] } else { self.find(b.parent)?.rest };
            Ok(([0.0, 0.0, 0.0, 1.0], sub(b.rest, from)))
        };
        self.0.iter().enumerate().map(offset).collect()
    }

    /// The pose in the character's space, by bone; an error when a bone does not hang from the root.
    fn world(&self, pose: &Pose) -> Result<HashMap<usize, (Quat, Vec3)>> {
        let mut world: HashMap<usize, (Quat, Vec3)> = HashMap::new();
        world.extend(self.0.iter().map(|b| b.id).zip(pose.iter().copied()).take(1));
        // (the records do not list parents first)
        while world.len() < self.0.len() {
            let before = world.len();
            for (b, &(q, t)) in self.0.iter().zip(pose) {
                if let (false, Some(&(pq, pt))) = (world.contains_key(&b.id), world.get(&b.parent)) {
                    world.insert(b.id, (mul(pq, q), add(pt, rotate(pq, t))));
                }
            }
            ensure!(world.len() > before, "a bone does not hang from the skeleton's root");
        }
        Ok(world)
    }

    /// A pose of `other`, the same bones hung from another root, as a pose of this skeleton.
    pub fn adopt(&self, other: &Skeleton, pose: &Pose) -> Result<Pose> {
        let mut world = other.world(pose)?;
        // a bone may turn around its other end there: back to this skeleton's joint
        for b in &other.0 {
            let shift = sub(self.find(b.id)?.rest, b.rest);
            if let Some((q, t)) = world.get_mut(&b.id) {
                *t = add(*t, rotate(*q, shift));
            }
        }
        let of = |id: usize| world.get(&id).copied().with_context(|| format!("the other skeleton has no bone {id}"));
        let local = |(i, b): (usize, &Bone)| {
            let (q, t) = of(b.id)?;
            if i == 0 {
                return Ok((q, t));
            }
            let (pq, pt) = of(b.parent)?;
            Ok((mul(inverse(pq), q), rotate(inverse(pq), sub(t, pt))))
        };
        self.0.iter().enumerate().map(local).collect()
    }

    /// Adds the joints and their skin, joint `i` being bone `i`. Returns the skin and the first joint's node.
    pub fn skin(&self, g: &mut Glb) -> Result<(usize, usize)> {
        let first = g.next_node();
        for (i, (b, (_, at))) in self.0.iter().zip(self.rest()?).enumerate() {
            let children = self.0.iter().enumerate().skip(1).filter(|(_, c)| c.parent == b.id);
            let children: Vec<usize> = children.map(|(j, _)| first + j).collect();
            let mut n = json!({"name": format!("bone_{:02}", b.id), "translation": position(at.map(|c| c as f32))});
            if !children.is_empty() {
                set(&mut n, "children", json!(children));
            }
            if i == 0 {
                g.root(n)
            } else {
                g.node(n)
            };
        }
        let bind = |b: &Bone| {
            let [x, y, z] = position(b.rest.map(|c| -c as f32));
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0]
        };
        let bind: Vec<[f32; 16]> = self.0.iter().map(bind).collect();
        let bind = g.mat4(&bind);
        let joints: Vec<usize> = (first..first + self.0.len()).collect();
        Ok((g.skin(json!({"joints": joints, "skeleton": first, "inverseBindMatrices": bind})), first))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) {
        assert!(sub(a, b).iter().all(|d| d.abs() < 1e-6), "{a:?} is not {b:?}");
    }

    fn bone(id: usize, parent: usize, y: f64) -> Bone {
        Bone { id, parent, object: 0, rest: [0.0, y, 0.0] }
    }

    #[test]
    fn the_order_of_rotations() {
        // Rx(90) * Rz(90) of +X: Rz takes X to Y, then Rx takes Y to Z
        close(rotate(euler([1024, 0, 1024]), [1.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_pose_from_the_foot_keeps_the_foot() {
        // hip, knee, foot; and the same from the foot, the shin hanging from the ankle
        let main = Skeleton::new(vec![bone(0, 0, 0.0), bone(1, 0, 100.0), bone(2, 1, 200.0)]).unwrap();
        let foot = Skeleton::new(vec![bone(2, 2, 200.0), bone(0, 1, 100.0), bone(1, 2, 200.0)]).unwrap();
        let mut pose = foot.rest().unwrap();
        pose[0] = (euler([100, 20, 3]), [5.0, 6.0, 7.0]);
        pose[1].0 = euler([500, 70, 0]);
        pose[2].0 = euler([-300, 0, 50]);
        let p = main.adopt(&foot, &pose).unwrap();
        close(p[1].1, [0.0, 100.0, 0.0]);
        close(main.world(&p).unwrap()[&2].1, [5.0, 6.0, 7.0]);
    }

    #[test]
    fn a_loose_or_looped_bone_is_an_error() {
        assert!(Skeleton::new(vec![bone(0, 0, 0.0), bone(1, 7, 0.0)]).is_err());
        assert!(Skeleton::new(vec![bone(0, 0, 0.0), bone(1, 2, 0.0), bone(2, 1, 0.0)]).is_err());
    }
}
