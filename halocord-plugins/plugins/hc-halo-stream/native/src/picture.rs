//! The picture of watched streams: brightness, contrast, saturation, hue and warmth, as
//! StreamEnhancer's Picture panel had them.
//!
//! Phoenix draws Go Live, cameras and its own previews as NV12 surfaces (DMA-BUF or uploaded
//! planes) through its GPUI fork's `fs_discord_surface`, whose fragment shader takes
//! `rgb = saturate((ycbcr_to_rgb · vec4(y, cb, cr, 1)).rgb)`. The 4x4 matrix (column-major, the
//! fourth column the offsets) is copied, for each surface each time it is drawn, from one of six
//! tables (BT.601, 709 and 2020, limited and full range; a second set for 16-bit pictures) by the
//! renderer's surface uniform function (`discord_surfaces.rs` `SurfaceExtra`, in the app's own
//! binary). A colour adjustment `rgb' = A · rgb + b` folds into that matrix exactly: each of the
//! first three columns becomes `A · column` and the fourth `A · column + b`. No shader changes,
//! nothing read back from the GPU, and a new adjustment shows on the next frame.
//!
//! (The `ycbcr_to_rgb` record builder native3 hooked first is reached only from Phoenix's own
//! GStreamer player, the "owned lane" that plays videos in chat; Go Live never goes through it.)
//!
//! The uniform function is found in the app's file (never its live code, which hooks rewrite) by
//! its table copy: four 16-byte loads from `[rsi + rax]` stored at `out + 0x00..0x40`. Its start
//! must be the prologue that keeps the output in `rbx` and the colour description in `r13`, and
//! the two tables it chooses between must hold BT.601's limited-range matrix first.

use crate::scan::{
   self,
   Library,
};

/// Where the matrix sits in the uniform the function fills: 16 `f32`s, column-major.
pub const MATRIX: usize = 0;

/// The function's start: `push rbp; push r15; push r14; push r13; push r12; push rbx;
/// sub rsp, 0x2c8; movaps xmm5, xmm0; mov r13, rdx; mov r15, rsi; mov rbx, rdi`.
pub const START: &str = "55 41 57 41 56 41 55 41 54 53 48 81 ec c8 02 00 00 0f 28 e8 49 89 d5 49 89 f7 48 89 fb";
/// Its two stack arguments, read as `mov r11d, [rsp + 0x308]` and `mov r15, [rsp + 0x300]` (the
/// frame is 0x2f8 bytes, so these are the first and second slots above the return address).
pub const STACK_ARGS: [&str; 2] = ["44 8b 9c 24 08 03 00 00", "4c 8b bc 24 00 03 00 00"];
/// The table copy: `movups xmm0..3, [rsi + rax + 0x00..0x30]` then
/// `movups [rbx + 0x30..0x00], xmm3..0`.
pub const COPY: &str = "0f 10 04 06 0f 10 4c 06 10 0f 10 54 06 20 0f 10 5c 06 30 \
                        0f 11 5b 30 0f 11 53 20 0f 11 4b 10 0f 11 03";
/// The choice of table set just before the copy: `lea rdx, [rip + 16-bit tables];
/// lea rsi, [rip + 8-bit tables]; cmp byte [rsp + 0x60], 0; cmovne rsi, rdx;
/// movzx eax, byte [rcx + rax]; shl eax, 6`.
pub const CHOICE: &str = "48 8d 15 .. .. .. .. 48 8d 35 .. .. .. .. 80 7c 24 60 00 48 0f 45 f2 0f b6 04 01 c1 e0 06";
/// BT.601 limited range, the first 8-bit table: Y, Cb and Cr columns, then the offsets.
pub const BT601_LIMITED: [f32; 16] = [
   1.164_383_6, 1.164_383_6, 1.164_383_6, 0.0, 0.0, -0.391_762_3, 2.017_232_1, 0.0, 1.596_026_8, -0.812_967_6, 0.0, 0.0,
   -0.874_202_2, 0.531_667_8, -1.085_630_8, 1.0,
];
/// The most bytes the function may have (2.0.100825's is 0x910).
const MOST_SIZE: u64 = 0x1000;
/// The most bytes from the table choice to the copy.
const MOST_CHOICE_TO_COPY: usize = 0x60;

/// Where the function is, relative to the app's load address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
   pub function: u64,
}

/// Finds the surface uniform function in the app's file.
///
/// # Errors
///
/// When any landmark is missing, found more than once, or not where it should be.
pub fn find_in_file(library: &Library) -> Result<Surface, String> {
   let copy = scan::pat(COPY);
   let hits = library.find(&copy)?;
   let [hit] = hits.as_slice() else {
      return Err(format!("the surface matrix copy was found {} times, not once", hits.len()));
   };
   let at = library.addr_of(*hit).ok_or("the copy is outside the file's segments")?;
   let starts = library.function_starts()?;
   let function = scan::function_of(&starts, at).ok_or("the copy is in no function")?;
   let end = starts.iter().copied().find(|start| *start > function).ok_or("the function has no end")?;
   let size = end - function;
   if size > MOST_SIZE {
      return Err(format!("the surface uniform function is {size} bytes, more than expected"));
   }
   let offset = library.offset_of(function).ok_or("the function is outside the file's segments")?;
   let code = library.read(offset, usize::try_from(size).map_err(|_| "size out of range")?)?;
   check_code(&code, function, |addr| {
      let at = library.offset_of(addr)?;
      let bytes = library.read(at, 64).ok()?;
      Some(std::array::from_fn(|i| f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap_or_default())))
   })?;
   Ok(Surface { function })
}

/// Checks the whole function's code: it starts as [`START`], reads each of its stack arguments
/// ([`STACK_ARGS`]) once, chooses its tables once ([`CHOICE`]) and copies one into the matrix
/// once ([`COPY`]) soon after, and its 8-bit tables begin with [`BT601_LIMITED`]. `table` reads
/// sixteen `f32`s at an address.
///
/// # Errors
///
/// When any of that does not hold.
pub fn check_code(code: &[u8], function: u64, table: impl Fn(u64) -> Option<[f32; 16]>) -> Result<(), String> {
   if !scan::matches(code, &scan::pat(START)) {
      return Err("the surface uniform function doesn't start as expected".to_owned());
   }
   for stack in STACK_ARGS {
      if scan::find(code, &scan::pat(stack)).len() != 1 {
         return Err("the surface uniform function doesn't read its two stack arguments once each".to_owned());
      }
   }
   let choice = scan::pat(CHOICE);
   let choices = scan::find(code, &choice);
   let [at] = choices.as_slice() else {
      return Err("the surface uniform function doesn't choose its tables as expected".to_owned());
   };
   let copies = scan::find(code, &scan::pat(COPY));
   let [copied] = copies.as_slice() else {
      return Err("the surface uniform function doesn't copy one table into its matrix".to_owned());
   };
   if *copied < *at + choice.len() || *copied - *at > MOST_CHOICE_TO_COPY {
      return Err("the surface uniform function's copy isn't right after its table choice".to_owned());
   }
   // The two `lea`s' targets: rdx (16-bit) at `at`, rsi (8-bit) at `at + 7`.
   let lea = |start: usize| -> Option<u64> {
      let disp = scan::i32_at(code, start + 3)?;
      (function + start as u64 + 7).checked_add_signed(i64::from(disp))
   };
   let eight = lea(*at + 7).ok_or("no 8-bit table")?;
   let near = |have: [f32; 16]| have.iter().zip(BT601_LIMITED).all(|(have, want)| (have - want).abs() < 1e-4);
   if !table(eight).is_some_and(near) {
      return Err("the surface uniform function's tables don't start with BT.601's".to_owned());
   }
   if lea(*at).is_none_or(|sixteen| sixteen <= eight) {
      return Err("the surface uniform function's 16-bit tables aren't after its 8-bit ones".to_owned());
   }
   Ok(())
}

/// A colour adjustment in RGB from 0 to 1: `rgb' = m · rgb + b`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
   pub m: [[f64; 3]; 3],
   pub b: [f64; 3],
}

/// The most any coefficient or offset may be, so garbage never draws a white or black screen
/// that would hide the video. The sliders at their ends with Enhance reach about 9.2.
const MOST: f64 = 32.0;

impl Affine {
   /// Reads `m=` and twelve numbers, row by row: three coefficients then the offset.
   #[must_use]
   pub fn parse(text: &str) -> Option<Self> {
      let numbers = text
         .strip_prefix("m=")?
         .split(',')
         .map(|number| number.trim().parse::<f64>().ok().filter(|n| n.is_finite() && n.abs() <= MOST))
         .collect::<Option<Vec<_>>>()?;
      let [m00, m01, m02, b0, m10, m11, m12, b1, m20, m21, m22, b2] = numbers.as_slice() else {
         return None;
      };
      let affine = Self { m: [[*m00, *m01, *m02], [*m10, *m11, *m12], [*m20, *m21, *m22]], b: [*b0, *b1, *b2] };
      (determinant(affine.m).abs() > 1e-6).then_some(affine)
   }
}

fn determinant(m: [[f64; 3]; 3]) -> f64 {
   m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
      + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// The surface matrix (16 `f32`s, column-major: Y, Cb and Cr columns, then the offsets) with
/// `adjust` folded in, or None when the result isn't finite. Each column's fourth value is kept.
#[must_use]
pub fn fold(matrix: [f32; 16], adjust: &Affine) -> Option<[f32; 16]> {
   let mut out = matrix;
   for column in 0..4 {
      let rgb = [0, 1, 2].map(|row| f64::from(matrix[column * 4 + row]));
      for row in 0..3 {
         let mut value = (0..3).map(|k| adjust.m[row][k] * rgb[k]).sum::<f64>();
         if column == 3 {
            value += adjust.b[row];
         }
         out[column * 4 + row] = value as f32;
      }
   }
   out.iter().all(|value| value.is_finite()).then_some(out)
}

#[cfg(test)]
mod tests {
   use super::*;

   /// The shader's draw: `(M · vec4(y, cb, cr, 1)).rgb`, before its saturate.
   fn draw(matrix: [f32; 16], codes: [f32; 3]) -> [f64; 3] {
      let v = [codes[0], codes[1], codes[2], 1.0];
      [0, 1, 2].map(|row| (0..4).map(|column| f64::from(matrix[column * 4 + row]) * f64::from(v[column])).sum())
   }

   #[test]
   fn folding_draws_the_adjusted_colour() {
      let adjust = Affine {
         m: [[1.3, 0.1, -0.05], [0.02, 1.1, 0.04], [-0.1, 0.07, 0.9]],
         b: [0.05, -0.03, 0.02],
      };
      let folded = fold(BT601_LIMITED, &adjust).expect("finite");
      for codes in [[0.1, 0.5, 0.5], [0.9, 0.2, 0.8], [0.5, 0.7, 0.3], [0.0627, 0.502, 0.502]] {
         let before = draw(BT601_LIMITED, codes);
         let want = [0, 1, 2].map(|row| (0..3).map(|k| adjust.m[row][k] * before[k]).sum::<f64>() + adjust.b[row]);
         let have = draw(folded, codes);
         for i in 0..3 {
            assert!((want[i] - have[i]).abs() < 1e-4, "{codes:?}: {want:?} vs {have:?}");
         }
      }
      assert_eq!([folded[3], folded[7], folded[11], folded[15]], [0.0, 0.0, 0.0, 1.0], "fourth values kept");
   }

   #[test]
   fn identity_changes_nothing_and_bad_input_is_refused() {
      let identity = Affine { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], b: [0.0; 3] };
      let same = fold(BT601_LIMITED, &identity).unwrap();
      assert!(same.iter().zip(BT601_LIMITED).all(|(a, b)| (a - b).abs() < 1e-6));
      assert_eq!(Affine::parse("m=1,0,0,0,0,1,0,0,0,0,1,0"), Some(identity));
      assert_eq!(Affine::parse("m=1,0,0,0,0,1,0,0,0,0,1"), None, "eleven numbers");
      assert_eq!(Affine::parse("m=1,0,0,0,1,0,0,0,1,0,0,0"), None, "a matrix that flattens colours");
      assert_eq!(Affine::parse("m=33,0,0,0,0,1,0,0,0,0,1,0"), None, "past the most");
      assert!(Affine::parse("m=9.2,0,0,0,0,9.2,0,0,0,0,9.2,0").is_some(), "the sliders' ends with Enhance");
      assert_eq!(Affine::parse("m=NaN,0,0,0,0,1,0,0,0,0,1,0"), None);
      assert_eq!(Affine::parse("1,0,0,0,0,1,0,0,0,0,1,0"), None);
      let mut huge = BT601_LIMITED;
      huge[0] = f32::MAX;
      assert_eq!(fold(huge, &Affine { m: [[32.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], b: [0.0; 3] }), None, "overflow");
   }

   /// A made-up function from the shapes alone, with its tables placed after it.
   fn made_up() -> (Vec<u8>, u64) {
      let function = 0x1000_u64;
      let bytes = |text: &str| scan::pat(text).into_iter().map(|byte| byte.unwrap_or(0)).collect::<Vec<_>>();
      let mut code = bytes(START);
      code.extend(bytes(STACK_ARGS[0]));
      code.extend(bytes(STACK_ARGS[1]));
      // lea rdx, [rip + disp] to 0x2040; lea rsi, [rip + disp] to 0x2000.
      let lea = |code: &mut Vec<u8>, prefix: [u8; 3], target: u64| {
         let next = function + code.len() as u64 + 7;
         code.extend(prefix);
         code.extend(i32::try_from(target as i64 - next as i64).unwrap().to_le_bytes());
      };
      lea(&mut code, [0x48, 0x8d, 0x15], 0x2040);
      lea(&mut code, [0x48, 0x8d, 0x35], 0x2000);
      code.extend(bytes("80 7c 24 60 00 48 0f 45 f2 0f b6 04 01 c1 e0 06"));
      code.extend(bytes(COPY));
      (code, function)
   }

   #[test]
   fn the_check_wants_start_stack_tables_and_copy() {
      let (code, function) = made_up();
      let tables = |addr: u64| (addr == 0x2000).then_some(BT601_LIMITED);
      assert_eq!(check_code(&code, function, tables), Ok(()));
      assert!(check_code(&code, function, |_| None).is_err(), "no tables");
      let mut short = code.clone();
      short.pop();
      assert!(check_code(&short, function, tables).is_err(), "the copy cut short");
      let mut other = code.clone();
      other[22] = 0x8a; // mov r13, rdx becomes another register
      assert!(check_code(&other, function, tables).is_err(), "another prologue");
      let mut third = code;
      let at = third.len() - scan::pat(COPY).len();
      third.splice(at..at, [0x44, 0x8b, 0x9c, 0x24, 0x08, 0x03, 0x00, 0x00]);
      assert!(check_code(&third, function, tables).is_err(), "a stack argument read twice");
   }
}
