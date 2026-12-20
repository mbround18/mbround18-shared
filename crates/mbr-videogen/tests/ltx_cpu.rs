//! CPU tests for the LTX-Video port (spec 023: T019 temporal tiling, T020 weights, T024
//! smoke, T031 per-token timesteps). Random toy weights, no model files, no GPU.
#![cfg(feature = "local")]

use std::collections::HashMap;
use std::error::Error;
use std::ops::ControlFlow;
use std::path::Path;

use candle_core::quantized::{GgmlDType, QTensor, gguf_file};
use candle_core::{DType, Device, IndexOp, Tensor};
use candle_nn::{VarBuilder, VarMap};
use mbr_imagegen::LoadError;
use mbr_videogen::local::Variant;
use mbr_videogen::local::ltx::config::{Preset, toy};
use mbr_videogen::local::ltx::t5::{T5Config, T5Encoder};
use mbr_videogen::local::ltx::transformer::{Fp8Weights, Transformer, video_coords};
use mbr_videogen::local::ltx::vae::{DecodeTiling, Vae};
use mbr_videogen::local::ltx::weights::{
    ModelFiles, Part, T5_FILE, TOKENIZER_FILE, WEIGHTS_FILE, map_name, native_name,
};
use mbr_videogen::local::ltx::{LatentShape, pack_latents, unpack_latents};

type R<T = ()> = Result<T, Box<dyn Error>>;

const CPU: Device = Device::Cpu;

/// Deterministic uniform values in [-0.5, 0.5).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        #[allow(clippy::cast_precision_loss)] // 24 random bits fit an f32 exactly
        let v = (self.0 >> 40) as f32 / (1_u64 << 24) as f32;
        v - 0.5
    }

    fn tensor(&mut self, shape: &[usize], scale: f32) -> candle_core::Result<Tensor> {
        let n = shape.iter().product::<usize>();
        let v: Vec<f32> = (0..n).map(|_| self.next() * scale).collect();
        Tensor::from_vec(v, shape, &CPU)
    }
}

/// Builds `T` twice from a `VarMap`: once to create every variable, then (after filling them
/// with seeded values scaled by 1/sqrt(fan-in)) for real.
fn random<T>(
    seed: u64,
    build: impl Fn(&VarBuilder) -> candle_core::Result<T>,
) -> R<(T, HashMap<String, Tensor>)> {
    let vm = VarMap::new();
    let vb = VarBuilder::from_varmap(&vm, DType::F32, &CPU);
    build(&vb)?;
    let mut rng = Lcg(seed);
    let mut all = HashMap::new();
    let mut vars: Vec<(String, candle_core::Var)> = vm
        .data()
        .lock()
        .map_err(|_| "poisoned")?
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    vars.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, var) in vars {
        let dims = var.dims().to_vec();
        let fan_in: usize = dims.iter().skip(1).product::<usize>().max(1);
        #[allow(clippy::cast_precision_loss)] // fan-in of toy layers is tiny
        let scale = 2.0 / (fan_in as f32).sqrt();
        let t = rng.tensor(&dims, scale)?;
        var.set(&t)?;
        all.insert(name, t);
    }
    Ok((build(&vb)?, all))
}

fn toy_models(seed: u64, preset: &Preset) -> R<(Transformer, Vae, HashMap<String, Tensor>)> {
    let (tr, tr_t) = random(seed, |vb| {
        Transformer::new(&preset.transformer, vb, &Fp8Weights::default())
    })?;
    let (vae, vae_t) = random(seed + 1, |vb| Vae::new(&preset.vae, vb))?;
    let mut native = HashMap::new();
    for (k, v) in tr_t {
        native.insert(native_name(Part::Transformer, &k), v);
    }
    for (k, v) in vae_t {
        native.insert(native_name(Part::Vae, &k), v);
    }
    Ok((tr, vae, native))
}

fn max_abs(t: &Tensor) -> R<f32> {
    Ok(t.abs()?.flatten_all()?.max(0)?.to_scalar::<f32>()?)
}

fn finite(t: &Tensor) -> R<bool> {
    let v = t.to_dtype(DType::F32)?.flatten_all()?.to_vec1::<f32>()?;
    Ok(v.iter().all(|x| x.is_finite()))
}

/// Inputs for the toy transformer at a 9-frame 64 × 64 clip, batch 2.
struct Inputs {
    shape: LatentShape,
    tokens: Tensor,
    text: Tensor,
    mask: Tensor,
    coords: Tensor,
}

fn inputs(p: &Preset) -> R<Inputs> {
    let shape = LatentShape::for_video(p.transformer.in_channels, 64, 64, 9);
    let mut rng = Lcg(7);
    let z = rng.tensor(
        &[2, shape.channels, shape.frames, shape.height, shape.width],
        2.0,
    )?;
    Ok(Inputs {
        shape,
        tokens: pack_latents(&z)?,
        text: rng.tensor(&[2, 5, p.transformer.caption_channels], 2.0)?,
        mask: Tensor::new(
            &[[1_f32, 1.0, 1.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0, 0.0]],
            &CPU,
        )?,
        coords: video_coords(2, shape.grid(), 25.0, &CPU)?,
    })
}

// ---------- T024: smoke ----------

#[test]
fn toy_transformer_and_vae_run_on_the_cpu() -> R {
    let p = toy();
    let (tr, vae, _) = toy_models(1, &p)?;
    let x = inputs(&p)?;
    assert_eq!(x.shape.grid(), (2, 2, 2));
    let t = Tensor::new(&[1000_f32, 500.0], &CPU)?;
    let out = tr.forward(&x.tokens, &x.text, Some(&x.mask), &t, &x.coords)?;
    assert_eq!(out.dims3()?, (2, 8, p.transformer.out_channels));
    assert!(finite(&out)?);

    let z = unpack_latents(&out, x.shape)?;
    let pixels = vae.decode(&z, &Tensor::new(&[0.05_f32, 0.05], &CPU)?)?;
    assert_eq!(pixels.dims5()?, (2, 3, 9, 64, 64));
    assert!(finite(&pixels)?);

    // Encoder: the clip back to its latent grid, and one picture to one latent frame.
    let lat = vae.encode(&pixels)?;
    assert_eq!(lat.dims5()?, (2, p.vae.latent_channels, 2, 2, 2));
    let one = vae.encode(&pixels.i((.., .., 0..1, .., ..))?)?;
    assert_eq!(one.dims5()?, (2, p.vae.latent_channels, 1, 2, 2));
    assert!(finite(&one)?);
    let back = vae.denormalize(&vae.normalize(&one)?)?;
    assert!(max_abs(&(back - &one)?)? < 1e-3);
    Ok(())
}

// ---------- T031: per-token timesteps ----------

#[test]
fn per_token_timesteps_equal_to_the_scalar_match_it() -> R {
    let preset = toy();
    let (tr, _, _) = toy_models(2, &preset)?;
    let inp = inputs(&preset)?;
    let n = inp.shape.tokens();
    let scalar = Tensor::new(&[938.5_f32, 703.4], &CPU)?;
    let per_token = scalar.unsqueeze(1)?.repeat((1, n))?;
    let by_clip = tr.forward(
        &inp.tokens,
        &inp.text,
        Some(&inp.mask),
        &scalar,
        &inp.coords,
    )?;
    let by_token = tr.forward(
        &inp.tokens,
        &inp.text,
        Some(&inp.mask),
        &per_token,
        &inp.coords,
    )?;
    assert!(max_abs(&(by_clip - by_token)?)? < 1e-5);
    Ok(())
}

/// Largest change per token between two `[B, N, C]` outputs, as `[N]` (max over B and C).
fn moved(a: &Tensor, b: &Tensor) -> R<Vec<f32>> {
    Ok((a - b)?.abs()?.max(2)?.max(0)?.to_vec1::<f32>()?)
}

#[test]
fn a_clean_first_frame_moves_its_own_tokens() -> R {
    // With no blocks the model is per-token, so only frame 0's tokens may move: this
    // isolates the final modulation. With blocks, frame 0 still moves the most directly,
    // and attention carries the change to the rest.
    for layers in [0, 2] {
        let mut preset = toy();
        preset.transformer.num_layers = layers;
        let (tr, _, _) = toy_models(3, &preset)?;
        let inp = inputs(&preset)?;
        let (n, f0) = (inp.shape.tokens(), inp.shape.tokens_per_frame());
        let base = Tensor::full(918.2_f32, (2, n), &CPU)?;
        let mask: Vec<f32> = (0..n).map(|i| if i < f0 { 0.0 } else { 1.0 }).collect();
        let cond = base.broadcast_mul(&Tensor::new(mask.as_slice(), &CPU)?.unsqueeze(0)?)?;
        let plain = tr.forward(&inp.tokens, &inp.text, Some(&inp.mask), &base, &inp.coords)?;
        let clean = tr.forward(&inp.tokens, &inp.text, Some(&inp.mask), &cond, &inp.coords)?;
        let delta = moved(&plain, &clean)?;
        let first = delta[..f0].iter().copied().fold(f32::INFINITY, f32::min);
        let rest = delta[f0..].iter().copied().fold(0.0_f32, f32::max);
        assert!(
            first > 1e-3,
            "layers {layers}: frame-0 tokens did not move: {delta:?}"
        );
        if layers == 0 {
            assert!(rest < 1e-7, "layers 0: other tokens moved: {delta:?}");
        }
    }
    Ok(())
}

// ---------- T019: decode tiling ----------

#[test]
fn default_maximum_decodes_in_one_piece() {
    let s = LatentShape::for_video(128, 768, 512, 97);
    assert_eq!(s.grid(), (13, 16, 24));
    let plan = DecodeTiling::default().plan(s.frames, s.height, s.width);
    assert!(plan.is_single());
    assert_eq!(plan.out_frames, 97);
}

#[test]
fn forced_tiles_cover_everything_and_keep_the_causal_overlap() {
    let s = LatentShape::for_video(128, 1216, 704, 97);
    assert_eq!(s.grid(), (13, 22, 38));
    let tiling = DecodeTiling {
        tile: 8,
        overlap: 2,
        chunk: 4,
        stride: 2,
    };
    let plan = tiling.plan(s.frames, s.height, s.width);
    assert!(plan.chunks.len() > 1 && plan.spatial.tiles.len() > 1);

    // Time: every latent frame decoded, every output frame written, each chunk after the
    // first starting inside the previous one (it sees at least one earlier latent frame).
    let mut latent = vec![false; s.frames];
    let mut tw = vec![0.0_f32; plan.out_frames];
    for (k, c) in plan.chunks.iter().enumerate() {
        latent[c.start..c.end].iter_mut().for_each(|v| *v = true);
        if k > 0 {
            let prev = plan.chunks[k - 1];
            assert!(
                c.start >= 1 && c.start < prev.end,
                "chunk {k}: {c:?} after {prev:?}"
            );
            assert_eq!(c.out_start, 8 * c.start + 1);
        }
        assert_eq!(c.out_end, 8 * (c.end - 1) + 1);
        for (i, w) in plan.temporal_weights(k).iter().enumerate() {
            assert!(*w > 0.0);
            tw[c.out_start + i] += w;
        }
    }
    assert!(latent.iter().all(|&v| v));
    assert_eq!(plan.chunks.last().map(|c| c.end), Some(s.frames));
    assert!(tw.iter().all(|w| (w - 1.0).abs() < 1e-6), "{tw:?}");

    // Space: every latent pixel covered; normalised weights sum to 1 everywhere.
    let (h, w) = (s.height, s.width);
    let mut sum = vec![0.0_f64; h * w];
    for (i, t) in plan.spatial.tiles.iter().enumerate() {
        let (rows, cols) = plan.spatial_weights(i, 1);
        for (y, r) in rows.iter().enumerate() {
            for (x, c) in cols.iter().enumerate() {
                sum[(t.y + y) * w + t.x + x] += f64::from(r * c);
            }
        }
    }
    assert!(sum.iter().all(|v| (v - 1.0).abs() < 1e-6));
    // At output scale too (per axis; the tiles form a grid).
    let mut rs = vec![0.0_f32; h * 32];
    let mut cs = vec![0.0_f32; w * 32];
    for (i, t) in plan.spatial.tiles.iter().enumerate() {
        let (rows, cols) = plan.spatial_weights(i, 32);
        if t.x == 0 {
            rows.iter()
                .enumerate()
                .for_each(|(y, v)| rs[t.y * 32 + y] += v);
        }
        if t.y == 0 {
            cols.iter()
                .enumerate()
                .for_each(|(x, v)| cs[t.x * 32 + x] += v);
        }
    }
    assert!(rs.iter().chain(&cs).all(|v| (v - 1.0).abs() < 1e-6));
}

#[test]
fn tiled_decode_matches_shapes_and_stops_when_asked() -> R {
    let p = toy();
    let (_, vae, _) = toy_models(4, &p)?;
    let z = Lcg(9).tensor(&[1, p.vae.latent_channels, 3, 2, 3], 2.0)?;
    let temb = Tensor::new(&[0.05_f32], &CPU)?;
    let plan = DecodeTiling {
        tile: 2,
        overlap: 1,
        chunk: 1,
        stride: 1,
    }
    .plan(3, 2, 3);
    assert_eq!((plan.chunks.len(), plan.spatial.tiles.len()), (2, 2));
    let mut seen = 0;
    let out = vae
        .decode_tiled(&z, &temb, &plan, &mut |i, n| {
            assert_eq!((i, n), (seen, plan.len()));
            seen += 1;
            ControlFlow::Continue(())
        })?
        .ok_or("stopped")?;
    assert_eq!(seen, plan.len());
    assert_eq!(out.dims5()?, (1, 3, 17, 64, 96));
    assert!(finite(&out)?);

    let whole = vae.decode(&z, &temb)?;
    assert_eq!(whole.dims5()?, out.dims5()?);

    let stopped = vae.decode_tiled(&z, &temb, &plan, &mut |i, _| {
        if i == 1 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })?;
    assert!(stopped.is_none());
    Ok(())
}

// ---------- T020: weights ----------

fn write_dir(dir: &Path, tensors: &HashMap<String, Tensor>, tokenizer: bool) -> R {
    candle_core::safetensors::save(tensors, dir.join(WEIGHTS_FILE))?;
    std::fs::create_dir_all(dir.join("text_encoder_gguf"))?;
    std::fs::write(dir.join(T5_FILE), b"not used here")?;
    if tokenizer {
        std::fs::write(dir.join(TOKENIZER_FILE), b"{}")?;
    }
    Ok(())
}

#[test]
fn unified_names_map_to_module_paths() -> R {
    let p = toy();
    let (_, _, mut native) = toy_models(5, &p)?;
    // Every fixture name maps back to a module path of the right part.
    for name in native.keys() {
        let (part, _) = map_name(name).ok_or("unmapped")?;
        let want = if name.starts_with("vae.") {
            Part::Vae
        } else {
            Part::Transformer
        };
        assert_eq!(part, want, "{name}");
    }
    assert!(native.contains_key("model.diffusion_model.patchify_proj.weight"));
    assert!(native.contains_key("vae.decoder.last_scale_shift_table"));
    assert!(native.contains_key("vae.encoder.down_blocks.8.res_blocks.0.conv1.conv.weight"));
    assert!(native.contains_key("vae.per_channel_statistics.mean-of-means"));
    // Statistics the model ignores ride along harmlessly.
    native.insert(
        "vae.per_channel_statistics.channel".to_owned(),
        Tensor::zeros(16, DType::F32, &CPU)?,
    );

    let dir = tempfile::tempdir()?;
    write_dir(dir.path(), &native, true)?;
    let files = ModelFiles::locate(dir.path(), Variant::Ltx2b)?;
    let fp = files.fingerprint(Variant::Ltx2b)?;
    assert_eq!(fp.len(), 64);
    assert_eq!(fp, files.fingerprint(Variant::Ltx2b)?);
    let (tr, vae) = files.load_models(Variant::Ltx2b, &p, DType::F32, &CPU)?;
    assert_eq!(tr.dtype(), DType::F32);
    assert_eq!(vae.dtype(), DType::F32);
    Ok(())
}

#[test]
fn a_missing_vae_tensor_is_named_without_a_path() -> R {
    let p = toy();
    let (_, _, mut native) = toy_models(6, &p)?;
    native.remove("vae.decoder.conv_in.conv.weight");
    let dir = tempfile::tempdir()?;
    write_dir(dir.path(), &native, true)?;
    let files = ModelFiles::locate(dir.path(), Variant::Ltx2b)?;
    let err = files
        .load_models(Variant::Ltx2b, &p, DType::F32, &CPU)
        .err()
        .ok_or("loaded")?;
    let LoadError::BadWeights(msg) = &err else {
        return Err(format!("unexpected {err:?}").into());
    };
    assert!(msg.contains("vae.decoder.conv_in.conv.weight"), "{msg}");
    let dir_text = dir.path().to_string_lossy();
    assert!(
        !msg.contains(dir_text.as_ref()) && !msg.contains('/'),
        "{msg}"
    );
    Ok(())
}

#[test]
fn locate_names_the_missing_part() -> R {
    let dir = tempfile::tempdir()?;
    assert_eq!(
        ModelFiles::locate(dir.path(), Variant::Ltx2b),
        Err(LoadError::MissingFile("transformer weights"))
    );
    write_dir(dir.path(), &HashMap::new(), false)?;
    assert_eq!(
        ModelFiles::locate(dir.path(), Variant::Ltx2b),
        Err(LoadError::MissingFile("tokenizer"))
    );
    std::fs::remove_file(dir.path().join(T5_FILE))?;
    assert_eq!(
        ModelFiles::locate(dir.path(), Variant::Ltx2b),
        Err(LoadError::MissingFile("text encoder"))
    );
    Ok(())
}

// ---------- T5 from a tiny GGUF ----------

#[test]
fn t5_reads_llama_cpp_names_and_honours_the_mask() -> R {
    let cfg = T5Config {
        vocab_size: 32,
        d_model: 8,
        d_kv: 4,
        d_ff: 16,
        num_layers: 2,
        num_heads: 2,
        relative_attention_num_buckets: 32,
        relative_attention_max_distance: 128,
        layer_norm_epsilon: 1e-6,
    };
    let mut rng = Lcg(11);
    let mut ts: Vec<(String, QTensor)> = Vec::new();
    let mut add = |name: String, shape: &[usize], rng: &mut Lcg| -> R {
        ts.push((
            name,
            QTensor::quantize(&rng.tensor(shape, 1.0)?, GgmlDType::F32)?,
        ));
        Ok(())
    };
    add("token_embd.weight".into(), &[32, 8], &mut rng)?;
    add("enc.output_norm.weight".into(), &[8], &mut rng)?;
    add("enc.blk.0.attn_rel_b.weight".into(), &[32, 2], &mut rng)?;
    for i in 0..2 {
        for (n, s) in [
            ("attn_q", [8, 8]),
            ("attn_k", [8, 8]),
            ("attn_v", [8, 8]),
            ("attn_o", [8, 8]),
            ("ffn_up", [16, 8]),
            ("ffn_gate", [16, 8]),
            ("ffn_down", [8, 16]),
        ] {
            add(format!("enc.blk.{i}.{n}.weight"), &s, &mut rng)?;
        }
        add(format!("enc.blk.{i}.attn_norm.weight"), &[8], &mut rng)?;
        add(format!("enc.blk.{i}.ffn_norm.weight"), &[8], &mut rng)?;
    }
    let mut buf = std::io::Cursor::new(Vec::new());
    let refs: Vec<(&str, &QTensor)> = ts.iter().map(|(n, t)| (n.as_str(), t)).collect();
    gguf_file::write(&mut buf, &[], &refs)?;
    buf.set_position(0);
    let t5 = T5Encoder::read(&mut buf, cfg, &CPU)?;
    assert_eq!(t5.d_model(), 8);

    let mask = Tensor::new(&[[1_u32, 1, 1, 0, 0]], &CPU)?;
    let a = t5.forward(&Tensor::new(&[[3_u32, 7, 9, 0, 0]], &CPU)?, Some(&mask))?;
    let b = t5.forward(&Tensor::new(&[[3_u32, 7, 9, 21, 30]], &CPU)?, Some(&mask))?;
    assert_eq!(a.dims3()?, (1, 5, 8));
    assert!(finite(&a)?);
    let d = max_abs(&(a.i((.., 0..3, ..))? - b.i((.., 0..3, ..))?)?)?;
    assert!(d < 1e-5, "padding leaked into real tokens: {d}");
    // Encoding only the real tokens (what the pipeline does) gives the padded encode's rows.
    let c = t5.forward(&Tensor::new(&[[3_u32, 7, 9]], &CPU)?, None)?;
    let d = max_abs(&(a.i((.., 0..3, ..))? - c)?)?;
    assert!(d < 1e-5, "trimmed encode differs from the padded one: {d}");
    Ok(())
}
