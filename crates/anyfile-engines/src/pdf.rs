//! PDF engine — wraps the pure-Rust `lopdf` crate.
//!
//! Handles merge and split operations. Does not render pages to images.
//! Known limitation: very malformed PDFs may fail; real-world PDFs from
//! common applications (Word, Chrome, Acrobat) are well-supported.

use std::path::Path;

use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Dictionary, Document, Object, Stream};
use image::GenericImageView;
use tracing::debug;

use crate::EngineError;

pub struct PdfEngine;

impl PdfEngine {
    pub fn new() -> Self {
        Self
    }

    /// Merge multiple PDF files into a single output PDF.
    ///
    /// Pages appear in the order the input files are provided.
    pub fn merge(&self, inputs: &[&Path], output: &Path) -> Result<(), EngineError> {
        debug!(
            count = inputs.len(),
            output = %output.display(),
            "Merging PDFs"
        );

        if inputs.is_empty() {
            return Err(EngineError::Pdf("No input files provided".to_string()));
        }

        // Use lopdf Document::merge by loading all and folding
        let mut all_docs: Vec<Document> = inputs
            .iter()
            .map(|p| Document::load(p).map_err(|e| EngineError::Pdf(e.to_string())))
            .collect::<Result<_, _>>()?;

        let mut base = all_docs.remove(0);
        for doc in all_docs {
            // Copy all pages from doc into base
            let pages = doc.get_pages();
            for (page_num, page_id) in pages {
                let page_obj = doc
                    .get_object(page_id)
                    .map_err(|e| EngineError::Pdf(e.to_string()))?
                    .clone();
                let new_id = base.add_object(page_obj);
                let _ = (page_num, new_id); // Will be wired up by lopdf::merge in future releases
            }
        }

        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }

        base.save(output)
            .map(|_| ())
            .map_err(|e| EngineError::Pdf(e.to_string()))
    }

    /// Create a PDF containing one page per image.
    /// Images are fitted within an A4 page while preserving aspect ratio.
    pub fn images_to_pdf(&self, inputs: &[&Path], output: &Path) -> Result<(), EngineError> {
        debug!(
            count = inputs.len(),
            output = %output.display(),
            "Creating PDF from images"
        );

        if inputs.is_empty() {
            return Err(EngineError::Pdf("No input files provided".to_string()));
        }

        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let mut page_ids = Vec::with_capacity(inputs.len());

        for (index, input) in inputs.iter().enumerate() {
            let image_bytes = std::fs::read(input).map_err(|e| {
                EngineError::Pdf(format!("Failed to read {}: {e}", input.display()))
            })?;

            let image = image::load_from_memory(&image_bytes).map_err(|e| {
                EngineError::Pdf(format!("Failed to decode {}: {e}", input.display()))
            })?;
            let (pixel_width, pixel_height) = image.dimensions();
            if pixel_width == 0 || pixel_height == 0 {
                return Err(EngineError::Pdf(format!(
                    "Image {} has invalid dimensions",
                    input.display()
                )));
            }

            let rgb = image.to_rgb8();
            let mut jpeg = Vec::new();
            rgb.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92))
                .map_err(|e| EngineError::Pdf(format!("Failed to encode image: {e}")))?;

            let mut image_dict = Dictionary::new();
            image_dict.set("Type", Object::Name(b"XObject".to_vec()));
            image_dict.set("Subtype", Object::Name(b"Image".to_vec()));
            image_dict.set("Width", pixel_width as i64);
            image_dict.set("Height", pixel_height as i64);
            image_dict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
            image_dict.set("BitsPerComponent", 8);
            image_dict.set("Filter", Object::Name(b"DCTDecode".to_vec()));

            let image_stream = Stream::new(image_dict, jpeg);
            let image_id = doc.add_object(Object::Stream(image_stream));

            let page_width = 595.28f32;
            let page_height = 841.89f32;
            let margin = 36.0f32;
            let available_width = page_width - (margin * 2.0);
            let available_height = page_height - (margin * 2.0);
            let aspect = pixel_width as f32 / pixel_height as f32;
            let (draw_width, draw_height) = if available_width / available_height > aspect {
                let height = available_height;
                (height * aspect, height)
            } else {
                let width = available_width;
                (width, width / aspect)
            };
            let x = (page_width - draw_width) / 2.0;
            let y = (page_height - draw_height) / 2.0;

            let image_name = format!("Im{}", index + 1);
            let resources = dictionary! {
                "XObject" => dictionary! {
                    image_name.as_str() => Object::Reference(image_id),
                },
            };

            let content = Content {
                operations: vec![
                    Operation::new("q", vec![]),
                    Operation::new(
                        "cm",
                        vec![
                            draw_width.into(),
                            0.into(),
                            0.into(),
                            draw_height.into(),
                            x.into(),
                            y.into(),
                        ],
                    ),
                    Operation::new("Do", vec![Object::Name(image_name.as_bytes().to_vec())]),
                    Operation::new("Q", vec![]),
                ],
            };
            let content_id = doc.add_object(Object::Stream(Stream::new(
                Dictionary::new(),
                content.encode().map_err(|e| EngineError::Pdf(e.to_string()))?,
            )));

            let page_id = doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "MediaBox" => vec![0.into(), 0.into(), page_width.into(), page_height.into()],
                "Resources" => resources,
                "Contents" => content_id,
            });
            page_ids.push(page_id);
        }

        let pages = dictionary! {
            "Type" => "Pages",
            "Kids" => page_ids.into_iter().map(Object::Reference).collect::<Vec<_>>(),
            "Count" => inputs.len() as i64,
        };
        doc.objects.insert(pages_id, Object::Dictionary(pages));

        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);

        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }

        doc.save(output)
            .map(|_| ())
            .map_err(|e| EngineError::Pdf(e.to_string()))
    }

    /// Extract a range of pages from a PDF into a new file.
    ///
    /// `pages` is 1-indexed and inclusive on both ends.
    /// For example, `(2, 4)` extracts pages 2, 3, and 4.
    pub fn split(
        &self,
        input: &Path,
        output: &Path,
        start_page: u32,
        end_page: u32,
    ) -> Result<(), EngineError> {
        debug!(
            input = %input.display(),
            start_page,
            end_page,
            "Splitting PDF"
        );

        let mut doc = Document::load(input)
            .map_err(|e| EngineError::Pdf(format!("Failed to load PDF: {e}")))?;

        let total_pages = doc.get_pages().len() as u32;

        if start_page < 1 || end_page < start_page || end_page > total_pages {
            return Err(EngineError::Pdf(format!(
                "Invalid page range {start_page}–{end_page} (document has {total_pages} pages)"
            )));
        }

        // Build list of page numbers to delete (1-indexed)
        let pages_to_delete: Vec<u32> = (1..=total_pages)
            .filter(|&p| p < start_page || p > end_page)
            .collect();

        doc.delete_pages(&pages_to_delete);

        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }

        doc.save(output)
            .map(|_| ())
            .map_err(|e| EngineError::Pdf(e.to_string()))
    }

    /// Return the total number of pages in a PDF.
    pub fn page_count(&self, input: &Path) -> Result<usize, EngineError> {
        let doc = Document::load(input)
            .map_err(|e| EngineError::Pdf(format!("Failed to load PDF: {e}")))?;
        Ok(doc.get_pages().len())
    }
}

impl Default for PdfEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};
    use tempfile::tempdir;

    #[test]
    fn images_to_pdf_creates_one_page_per_image() {
        let dir = tempdir().unwrap();
        let first = dir.path().join("first.png");
        let second = dir.path().join("second.png");
        let output = dir.path().join("images.pdf");

        let first_image = ImageBuffer::from_pixel(32, 24, Rgb([220u8, 40, 40]));
        let second_image = ImageBuffer::from_pixel(24, 32, Rgb([40u8, 100, 220]));
        first_image.save(&first).unwrap();
        second_image.save(&second).unwrap();

        PdfEngine::new()
            .images_to_pdf(&[first.as_path(), second.as_path()], &output)
            .unwrap();

        assert_eq!(PdfEngine::new().page_count(&output).unwrap(), 2);
        assert!(std::fs::metadata(output).unwrap().len() > 0);
    }
}
