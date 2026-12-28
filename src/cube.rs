use kewb::{Color, CubieCube, FaceCube, Move};

/// The six faces of a 3x3x3 Rubik's cube in WCA standard orientation:
/// U = White, R = Red, F = Green, D = Yellow, L = Orange, B = Blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    U = 0,
    R = 1,
    F = 2,
    D = 3,
    L = 4,
    B = 5,
}

/// Represents the 54 stickers of a 3x3x3 Rubik's cube.
#[derive(Debug, Clone, PartialEq)]
pub struct CubeState {
    /// 6 faces (U, R, F, D, L, B), each 3 rows x 3 cols in standard viewing orientation.
    pub faces: [[[Color; 3]; 3]; 6],
}

impl Default for CubeState {
    fn default() -> Self {
        Self::solved()
    }
}

impl CubeState {
    /// Returns a solved 3x3x3 cube.
    pub fn solved() -> Self {
        Self::from_face_cube(&FaceCube::default())
    }

    /// Creates a `CubeState` by applying a sequence of WCA moves to a solved cube.
    pub fn from_moves(moves: &[Move]) -> Self {
        let mut cubie = CubieCube::default();
        for &m in moves {
            cubie = cubie.apply_move(m);
        }
        let face_cube = FaceCube::try_from(&cubie).expect("applied moves always yield valid state");
        Self::from_face_cube(&face_cube)
    }

    /// Parses a whitespace-separated WCA scramble string and returns the resulting cube state.
    #[allow(dead_code)]
    pub fn from_scramble(scramble: &str) -> Result<Self, String> {
        let moves = kewb::scramble::scramble_from_str(scramble)
            .map_err(|e| format!("invalid scramble: {e:?}"))?;
        Ok(Self::from_moves(&moves))
    }

    /// Converts a `kewb::FaceCube` (U-R-F-D-L-B, 9 facelets each) into 3x3 face grids.
    pub fn from_face_cube(fc: &FaceCube) -> Self {
        let mut faces = [[[Color::U; 3]; 3]; 6];
        for (face_idx, face) in faces.iter_mut().enumerate() {
            let offset = face_idx * 9;
            for (r, row) in face.iter_mut().enumerate() {
                for (c, cell) in row.iter_mut().enumerate() {
                    *cell = fc.f[offset + r * 3 + c];
                }
            }
        }
        Self { faces }
    }

    /// Returns the 3x3 sticker grid for a given face.
    pub fn face(&self, face: Face) -> &[[Color; 3]; 3] {
        &self.faces[face as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solved_cube_has_uniform_faces() {
        let cube = CubeState::solved();
        let expected = [
            (Face::U, Color::U),
            (Face::R, Color::R),
            (Face::F, Color::F),
            (Face::D, Color::D),
            (Face::L, Color::L),
            (Face::B, Color::B),
        ];
        for (face, color) in expected {
            for r in 0..3 {
                for c in 0..3 {
                    assert_eq!(cube.face(face)[r][c], color);
                }
            }
        }
    }

    #[test]
    fn move_order_four_returns_to_solved() {
        for m in ["U", "D", "R", "L", "F", "B"] {
            let scr = format!("{m} {m} {m} {m}");
            assert_eq!(CubeState::from_scramble(&scr).unwrap(), CubeState::solved());
        }
    }

    #[test]
    fn move_and_inverse_cancel() {
        for (a, b) in [
            ("U", "U'"),
            ("D", "D'"),
            ("R", "R'"),
            ("L", "L'"),
            ("F", "F'"),
            ("B", "B'"),
            ("U2", "U2"),
            ("R2", "R2"),
        ] {
            let scr = format!("{a} {b}");
            assert_eq!(CubeState::from_scramble(&scr).unwrap(), CubeState::solved());
        }
    }

    #[test]
    fn sexy_move_six_times_is_identity() {
        let scr = "R U R' U' ".repeat(6);
        assert_eq!(CubeState::from_scramble(&scr).unwrap(), CubeState::solved());
    }

    #[test]
    fn r_move_moves_f_right_column_to_u_right_column() {
        // After a single clockwise R move:
        // F's right column (col 2) moves up to U's right column (col 2),
        // D's right column moves to F's right column,
        // U's right column moves to B's left column (col 0).
        let cube = CubeState::from_scramble("R").unwrap();
        for r in 0..3 {
            assert_eq!(cube.face(Face::U)[r][2], Color::F);
            assert_eq!(cube.face(Face::F)[r][2], Color::D);
            assert_eq!(cube.face(Face::D)[r][2], Color::B);
            assert_eq!(cube.face(Face::B)[r][0], Color::U);
        }
    }

    #[test]
    fn u_move_cycles_top_rows_clockwise() {
        // Looking at U from above, clockwise U moves:
        // F top row -> L top row -> B top row -> R top row -> F top row.
        let cube = CubeState::from_scramble("U").unwrap();
        for c in 0..3 {
            assert_eq!(cube.face(Face::L)[0][c], Color::F);
            assert_eq!(cube.face(Face::B)[0][c], Color::L);
            assert_eq!(cube.face(Face::R)[0][c], Color::B);
            assert_eq!(cube.face(Face::F)[0][c], Color::R);
        }
    }
}
