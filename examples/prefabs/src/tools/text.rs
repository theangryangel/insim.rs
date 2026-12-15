use insim::{
    core::{
        heading::ObjectHeading,
        object::{ObjectCoordinate, letterboard_rb, letterboard_wy, painted},
    },
    insim::ObjectInfo,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Painted,
    Sign,
}

#[derive(Debug, Clone, Copy)]
enum SignBoard {
    Wy(letterboard_wy::LetterboardWYColour),
    Rb(letterboard_rb::LetterboardRBColour),
}

pub fn build_at(
    text: &str,
    anchor: ObjectCoordinate,
    anchor_heading: ObjectHeading,
    anchor_obj: Option<&ObjectInfo>,
    kind: TextKind,
) -> Vec<ObjectInfo> {
    const SPACING_RAW_UNITS: i32 = 16;
    const PADDING_SLOTS: i32 = 2;

    let (dir_heading, obj_heading) = match (kind, anchor_obj) {
        (TextKind::Sign, Some(ObjectInfo::LetterboardWY(_) | ObjectInfo::LetterboardRB(_))) => {
            (anchor_heading.opposite(), anchor_heading)
        },
        (TextKind::Sign, _) => (anchor_heading, anchor_heading.opposite()),
        (TextKind::Painted, _) => (anchor_heading, anchor_heading),
    };

    let radians = dir_heading.to_radians();
    let right_x = radians.cos();
    let right_y = radians.sin();
    let anchor_x = f64::from(anchor.x);
    let anchor_y = f64::from(anchor.y);

    let paint_colour = match anchor_obj {
        Some(ObjectInfo::PaintLetters(l)) => l.colour,
        _ => painted::PaintColour::Yellow,
    };
    let default_floating = anchor_obj
        .map(|obj| obj.floating().unwrap_or(anchor.z > 0))
        .unwrap_or(false);
    let paint_floating = match anchor_obj {
        Some(ObjectInfo::PaintLetters(l)) => l.floating,
        _ => default_floating,
    };

    let sign_board = match anchor_obj {
        Some(ObjectInfo::LetterboardWY(b)) => SignBoard::Wy(b.colour),
        Some(ObjectInfo::LetterboardRB(b)) => SignBoard::Rb(b.colour),
        _ => SignBoard::Wy(letterboard_wy::LetterboardWYColour::White),
    };
    let sign_floating = default_floating;

    text.chars()
        .enumerate()
        .filter_map(|(index, ch)| {
            let slot = i32::try_from(index).ok()?.saturating_add(PADDING_SLOTS);
            let offset = f64::from(slot.saturating_mul(SPACING_RAW_UNITS));
            let xyz = ObjectCoordinate {
                x: crate::clamp_i16((anchor_x + (right_x * offset)).round() as i32),
                y: crate::clamp_i16((anchor_y + (right_y * offset)).round() as i32),
                z: anchor.z,
            };

            match kind {
                TextKind::Painted => {
                    let character = painted::Character::try_from(ch).ok()?;
                    Some(ObjectInfo::PaintLetters(painted::Letters {
                        xyz,
                        colour: paint_colour,
                        character,
                        heading: obj_heading,
                        floating: paint_floating,
                    }))
                },
                TextKind::Sign => {
                    let character = letterboard_rb::Character::try_from(ch).ok()?;
                    match sign_board {
                        SignBoard::Wy(colour) => {
                            Some(ObjectInfo::LetterboardWY(letterboard_wy::LetterboardWY {
                                xyz,
                                colour,
                                heading: obj_heading,
                                character,
                                floating: sign_floating,
                            }))
                        },
                        SignBoard::Rb(colour) => {
                            Some(ObjectInfo::LetterboardRB(letterboard_rb::LetterboardRB {
                                xyz,
                                colour,
                                heading: obj_heading,
                                character,
                                floating: sign_floating,
                            }))
                        },
                    }
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_obj;

    #[test]
    fn painted_skips_spaces_and_signs_use_blank_facing_viewer() {
        let anchor = test_obj(0.0, 0.0, 4, ObjectHeading::NORTH);
        let painted = build_at(
            "A B",
            *anchor.position(),
            ObjectHeading::NORTH,
            Some(&anchor),
            TextKind::Painted,
        );
        assert_eq!(painted.len(), 2);
        assert_eq!(painted[0].position().x, 32);
        assert_eq!(painted[1].position().x, 64);

        let signs = build_at(
            "A B",
            *anchor.position(),
            ObjectHeading::NORTH,
            Some(&anchor),
            TextKind::Sign,
        );
        assert_eq!(signs.len(), 3);
        let ObjectInfo::LetterboardWY(space) = &signs[1] else {
            panic!("expected LetterboardWY");
        };
        assert_eq!(space.character, letterboard_rb::Character::Blank);
        assert_eq!(space.heading, ObjectHeading::NORTH.opposite());
    }

    #[test]
    fn signs_inherit_rb_anchor_colour_and_direction() {
        let anchor = ObjectInfo::LetterboardRB(letterboard_rb::LetterboardRB {
            xyz: ObjectCoordinate { x: 0, y: 0, z: 8 },
            colour: letterboard_rb::LetterboardRBColour::Blue,
            heading: ObjectHeading::SOUTH,
            character: letterboard_rb::Character::A,
            floating: true,
        });
        let objs = build_at(
            "HI",
            *anchor.position(),
            ObjectHeading::SOUTH,
            Some(&anchor),
            TextKind::Sign,
        );
        let ObjectInfo::LetterboardRB(first) = &objs[0] else {
            panic!("expected LetterboardRB");
        };
        assert_eq!(first.colour, letterboard_rb::LetterboardRBColour::Blue);
        assert_eq!(first.heading, ObjectHeading::SOUTH);
        assert!(first.floating);
        assert_eq!(first.xyz.x, 32);
        assert_eq!(objs[1].position().x, 48);
    }
}
