use crate::error::{CompactorError, Result};
use crate::image_engine::encode_jpeg_bytes;
use crate::types::{ChromaSubsampling, PdfMode, PdfSettings};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use image::{imageops::FilterType, DynamicImage, GrayImage, RgbImage};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::io::{Read, Write};
use std::path::Path;

fn is_name(obj: &Object, target: &[u8]) -> bool {
    matches!(obj, Object::Name(n) if n.as_slice() == target)
}

fn effective_params(settings: &PdfSettings) -> (bool, u8, u32, bool) {
    match settings.mode {
        PdfMode::Lossless => (false, 100, 3000, false),
        PdfMode::Balanced => (true, 72, 1600, settings.grayscale),
        PdfMode::High => (true, 52, 1200, settings.grayscale),
        PdfMode::Extreme => (true, 30, 850, true),
        PdfMode::Custom => (
            true,
            settings.image_quality.clamp(15, 98),
            settings.max_image_dimension.clamp(320, 4000),
            settings.grayscale,
        ),
    }
}

fn try_recompress_image_stream(
    dict: &Dictionary,
    content: &[u8],
    quality: u8,
    max_dim: u32,
    grayscale: bool,
) -> Option<(Vec<u8>, u32, u32, bool)> {
    // Skip images with SMask / alpha / Decode / ImageMask to keep PDF visually intact
    if dict.get(b"SMask").is_ok() || dict.get(b"ImageMask").is_ok() {
        return None;
    }

    let filter = dict.get(b"Filter").ok();
    let is_dct = matches!(filter, Some(Object::Name(n)) if n.as_slice() == b"DCTDecode");
    let is_flate = matches!(filter, Some(Object::Name(n)) if n.as_slice() == b"FlateDecode");
    let is_raw = filter.is_none();

    let img: DynamicImage = if is_dct {
        image::load_from_memory_with_format(content, image::ImageFormat::Jpeg).ok()?
    } else if is_flate || is_raw {
        let w = dict.get(b"Width").ok()?.as_i64().ok()? as u32;
        let h = dict.get(b"Height").ok()?.as_i64().ok()? as u32;
        let bpc = dict
            .get(b"BitsPerComponent")
            .ok()?
            .as_i64()
            .ok()
            .unwrap_or(8);
        if bpc != 8 || w == 0 || h == 0 || w > 12000 || h > 12000 {
            return None;
        }
        let decoded = if is_flate {
            let mut dec = ZlibDecoder::new(content);
            let mut out = Vec::new();
            dec.read_to_end(&mut out).ok()?;
            out
        } else {
            content.to_vec()
        };

        let cs = dict.get(b"ColorSpace").ok();
        let is_rgb = matches!(cs, Some(Object::Name(n)) if n.as_slice() == b"DeviceRGB");
        let is_gray = matches!(cs, Some(Object::Name(n)) if n.as_slice() == b"DeviceGray");

        if is_rgb && decoded.len() == (w as usize) * (h as usize) * 3 {
            let rgb = RgbImage::from_raw(w, h, decoded)?;
            DynamicImage::ImageRgb8(rgb)
        } else if is_gray && decoded.len() == (w as usize) * (h as usize) {
            let g = GrayImage::from_raw(w, h, decoded)?;
            DynamicImage::ImageLuma8(g)
        } else {
            return None;
        }
    } else {
        return None;
    };

    let mut processed = if img.width() > max_dim || img.height() > max_dim {
        img.resize(max_dim, max_dim, FilterType::Lanczos3)
    } else {
        img
    };

    let out_gray = grayscale || matches!(processed, DynamicImage::ImageLuma8(_));
    if out_gray && !matches!(processed, DynamicImage::ImageLuma8(_)) {
        processed = DynamicImage::ImageLuma8(processed.to_luma8());
    }

    let nw = processed.width();
    let nh = processed.height();
    let encoded = encode_jpeg_bytes(&processed, quality, false, ChromaSubsampling::S420).ok()?;
    if encoded.len() + 64 < content.len() {
        Some((encoded, nw, nh, out_gray))
    } else {
        None
    }
}

pub fn compress_pdf(input_path: &Path, output_path: &Path, settings: &PdfSettings) -> Result<()> {
    let mut doc = Document::load(input_path)
        .map_err(|e| CompactorError::Pdf(format!("Falha ao abrir PDF: {e}")))?;

    let (recompress_images, img_quality, max_dim, grayscale) = effective_params(settings);

    if settings.strip_metadata {
        doc.trailer.remove(b"Info");
        if let Ok(root_id) = doc.trailer.get(b"Root").and_then(|o| o.as_reference()) {
            if let Ok(cat) = doc.get_object_mut(root_id).and_then(|o| o.as_dict_mut()) {
                cat.remove(b"Metadata");
            }
        }
    }

    let obj_ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    for id in obj_ids {
        if let Some(Object::Stream(stream)) = doc.objects.get_mut(&id) {
            let is_image = stream
                .dict
                .get(b"Subtype")
                .map(|v| is_name(v, b"Image"))
                .unwrap_or(false);

            if is_image && recompress_images {
                if let Some((jpeg_bytes, nw, nh, is_gray)) = try_recompress_image_stream(
                    &stream.dict,
                    &stream.content,
                    img_quality,
                    max_dim,
                    grayscale,
                ) {
                    stream
                        .dict
                        .set(b"Filter".to_vec(), Object::Name(b"DCTDecode".to_vec()));
                    stream
                        .dict
                        .set(b"Width".to_vec(), Object::Integer(nw as i64));
                    stream
                        .dict
                        .set(b"Height".to_vec(), Object::Integer(nh as i64));
                    stream
                        .dict
                        .set(b"BitsPerComponent".to_vec(), Object::Integer(8));
                    stream.dict.set(
                        b"ColorSpace".to_vec(),
                        Object::Name(if is_gray {
                            b"DeviceGray".to_vec()
                        } else {
                            b"DeviceRGB".to_vec()
                        }),
                    );
                    stream.dict.remove(b"DecodeParms");
                    stream.dict.remove(b"Predictor");
                    stream
                        .dict
                        .set(b"Length".to_vec(), Object::Integer(jpeg_bytes.len() as i64));
                    stream.content = jpeg_bytes;
                    continue;
                }
            }

            if settings.recompress_streams && !is_image {
                let is_flate = stream
                    .dict
                    .get(b"Filter")
                    .map(|v| is_name(v, b"FlateDecode"))
                    .unwrap_or(false);
                if is_flate && stream.dict.get(b"DecodeParms").is_err() {
                    let mut dec = ZlibDecoder::new(stream.content.as_slice());
                    let mut raw = Vec::new();
                    if dec.read_to_end(&mut raw).is_ok() {
                        let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
                        if enc.write_all(&raw).is_ok() {
                            if let Ok(recomp) = enc.finish() {
                                if recomp.len() < stream.content.len() {
                                    stream.dict.set(
                                        b"Length".to_vec(),
                                        Object::Integer(recomp.len() as i64),
                                    );
                                    stream.content = recomp;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    doc.prune_objects();
    doc.delete_zero_length_streams();
    doc.compress();
    doc.save(output_path)
        .map_err(|e| CompactorError::Pdf(format!("Falha ao salvar PDF: {e}")))?;

    Ok(())
}
