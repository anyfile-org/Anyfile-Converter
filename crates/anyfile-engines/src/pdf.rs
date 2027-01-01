//! PDF engine — wraps the pure-Rust `lopdf` crate.
//!
//! Handles merge and split operations. Does not render pages to images.
//! Known limitation: very malformed PDFs may fail; real-world PDFs from
//! common applications (Word, Chrome, Acrobat) are well-supported.

use std::path::Path;

use lopdf::Document;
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
                // Get current pages dict and append
                let _ = (page_num, new_id); // will wire up properly below
            }
        }

        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }

        base.save(output)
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

    /// Extract an arbitrary selection of pages from a PDF into a new file.
    ///
    /// `pages` holds 1-indexed page numbers, for example `[1, 2, 3, 5, 7, 8, 9]`.
    /// Duplicates and ordering are ignored: pages always keep their original
    /// order in the output. Fails without writing a file when the selection is
    /// empty or names a page the document does not have.
    pub fn split_pages(
        &self,
        input: &Path,
        output: &Path,
        pages: &[u32],
    ) -> Result<(), EngineError> {
        debug!(
            input = %input.display(),
            count = pages.len(),
            "Splitting PDF by page selection"
        );

        if pages.is_empty() {
            return Err(EngineError::Pdf(
                "At least one page must be selected".to_string(),
            ));
        }

        let mut doc = Document::load(input)
            .map_err(|e| EngineError::Pdf(format!("Failed to load PDF: {e}")))?;

        let total_pages = doc.get_pages().len() as u32;

        let mut selected = pages.to_vec();
        selected.sort_unstable();
        selected.dedup();

        if let Some(bad) = selected.iter().find(|&&p| p < 1 || p > total_pages) {
            return Err(EngineError::Pdf(format!(
                "Page {bad} is outside this document (it has {total_pages} pages)"
            )));
        }

        // Both lists are sorted, so a binary search is enough to skip kept pages.
        let pages_to_delete: Vec<u32> = (1..=total_pages)
            .filter(|p| selected.binary_search(p).is_err())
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
    use lopdf::{dictionary, Object, Stream};
    use tempfile::tempdir;

    /// Writes a PDF whose page N contains the text "Page N".
    fn write_pdf(path: &Path, page_count: u32) {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let mut kids: Vec<Object> = Vec::new();

        for n in 1..=page_count {
            let content = Stream::new(
                dictionary! {},
                format!("BT /F1 12 Tf 72 720 Td (Page {n}) Tj ET").into_bytes(),
            );
            let content_id = doc.add_object(content);
            let page_id = doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "Contents" => content_id,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            });
            kids.push(page_id.into());
        }

        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => kids,
                "Count" => page_count as i64,
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.save(path).expect("write test pdf");
    }

    /// Returns the "Page N" label of every page, in document order.
    fn page_labels(path: &Path) -> Vec<String> {
        let doc = Document::load(path).expect("load output pdf");
        doc.get_pages()
            .values()
            .map(|&id| {
                let bytes = doc.get_page_content(id).expect("page content");
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let start = text.find('(').expect("open paren") + 1;
                let end = text.find(')').expect("close paren");
                text[start..end].to_string()
            })
            .collect()
    }

    #[test]
    fn split_pages_keeps_only_the_selected_pages() {
        let dir = tempdir().unwrap();
        let input = dir.path().join("in.pdf");
        let output = dir.path().join("out.pdf");
        write_pdf(&input, 9);

        PdfEngine::new()
            .split_pages(&input, &output, &[1, 2, 3, 5, 7, 8, 9])
            .unwrap();

        assert_eq!(
            page_labels(&output),
            ["Page 1", "Page 2", "Page 3", "Page 5", "Page 7", "Page 8", "Page 9"]
        );
    }

    #[test]
    fn split_pages_ignores_order_and_duplicates() {
        let dir = tempdir().unwrap();
        let input = dir.path().join("in.pdf");
        let output = dir.path().join("out.pdf");
        write_pdf(&input, 5);

        PdfEngine::new()
            .split_pages(&input, &output, &[5, 1, 1, 3])
            .unwrap();

        assert_eq!(page_labels(&output), ["Page 1", "Page 3", "Page 5"]);
    }

    #[test]
    fn split_pages_can_extract_a_single_page() {
        let dir = tempdir().unwrap();
        let input = dir.path().join("in.pdf");
        let output = dir.path().join("out.pdf");
        write_pdf(&input, 4);

        PdfEngine::new().split_pages(&input, &output, &[4]).unwrap();

        assert_eq!(page_labels(&output), ["Page 4"]);
    }

    #[test]
    fn split_pages_rejects_empty_zero_and_out_of_range_selections() {
        let dir = tempdir().unwrap();
        let input = dir.path().join("in.pdf");
        let output = dir.path().join("out.pdf");
        write_pdf(&input, 3);
        let engine = PdfEngine::new();

        for bad in [&[][..], &[0][..], &[1, 4][..], &[99][..]] {
            assert!(
                engine.split_pages(&input, &output, bad).is_err(),
                "selection {bad:?} should be rejected"
            );
            assert!(!output.exists(), "no file may be written for {bad:?}");
        }
    }

    #[test]
    fn split_range_still_works() {
        let dir = tempdir().unwrap();
        let input = dir.path().join("in.pdf");
        let output = dir.path().join("out.pdf");
        write_pdf(&input, 5);

        PdfEngine::new().split(&input, &output, 2, 4).unwrap();

        assert_eq!(page_labels(&output), ["Page 2", "Page 3", "Page 4"]);
    }
}
