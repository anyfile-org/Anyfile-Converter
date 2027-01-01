use anyfile_core::{
    job::JobRequest,
    progress::ProgressReporter,
    tool::{EngineKind, JobOutput, ToolCategory, ToolError, ToolMetadata},
    Tool,
};
use anyfile_engines::pdf::PdfEngine;
use anyfile_fs::{validate_input_path, OutputConfig as FsOutputConfig, OutputPath};
use tokio_util::sync::CancellationToken;

// ─────────────────────────────────────────────────────────────────────────────
// PDF Merge
// ─────────────────────────────────────────────────────────────────────────────

pub struct PdfMerge {
    meta: ToolMetadata,
    engine: PdfEngine,
}

impl Default for PdfMerge {
    fn default() -> Self {
        Self::new()
    }
}

impl PdfMerge {
    pub fn new() -> Self {
        Self {
            meta: ToolMetadata {
                id: "pdf.merge".to_string(),
                name: "Merge PDFs".to_string(),
                description: "Combine multiple PDF files into one. Pages appear in the order files are provided.".to_string(),
                category: ToolCategory::Pdf,
                input_extensions: vec!["pdf".to_string()],
                output_extension: "pdf".to_string(),
                requires_engine: EngineKind::BuiltIn,
            },
            engine: PdfEngine::new(),
        }
    }
}

#[async_trait::async_trait]
impl Tool for PdfMerge {
    fn metadata(&self) -> &ToolMetadata {
        &self.meta
    }

    fn validate(&self, request: &JobRequest) -> Result<(), ToolError> {
        if request.input_files.len() < 2 {
            return Err(ToolError::InvalidOptions(
                "Merging requires at least 2 PDF files.".to_string(),
            ));
        }
        for path in &request.input_files {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if ext != "pdf" {
                return Err(ToolError::UnsupportedFormat(format!(
                    "Expected PDF, got: .{ext}"
                )));
            }
        }
        Ok(())
    }

    async fn execute(
        &self,
        request: &JobRequest,
        progress: ProgressReporter,
        cancel: CancellationToken,
    ) -> Result<JobOutput, ToolError> {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }

        progress.set_percent(10, Some("Validating files…"));

        // Validate all inputs
        let mut validated = Vec::new();
        for input in &request.input_files {
            let path = validate_input_path(input)
                .map_err(|e| ToolError::ProcessingFailed(e.to_string()))?;
            validated.push(path);
        }

        progress.set_percent(20, Some("Merging PDFs…"));

        let refs: Vec<&std::path::Path> = validated.iter().map(|p| p.as_path()).collect();

        let fs_config = FsOutputConfig::from(&request.output_config);
        let _output_path = OutputPath::resolve(&fs_config, &validated[0], "pdf", 0)
            .map_err(|e| ToolError::OutputError(e.to_string()))?;

        // Use a custom name for merged output
        let merged_name = "merged.pdf";
        let output = request.output_config.directory.join(merged_name);

        self.engine
            .merge(&refs, &output)
            .map_err(|e| ToolError::ProcessingFailed(e.to_string()))?;

        progress.set_percent(100, None);

        Ok(JobOutput {
            output_files: vec![output],
            per_file_errors: vec![],
        })
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// PDF Split
// ─────────────────────────────────────────────────────────────────────────────

/// Most pages one split request may name.
const MAX_SELECTED_PAGES: usize = 10_000;

const SPLIT_OPTIONS_HELP: &str =
    "Split requires a 'pages' list, or both 'start_page' and 'end_page'.";

/// Options for PDF split — parsed from `request.options`.
///
/// Two forms are accepted:
/// - `{ "pages": [1, 2, 3, 5, 7, 8, 9] }` — individual pages (takes priority);
/// - `{ "start_page": 2, "end_page": 4 }` — one continuous range.
#[derive(serde::Deserialize)]
pub struct SplitOptions {
    /// First page of a continuous range (1-indexed, inclusive).
    #[serde(default)]
    pub start_page: Option<u32>,
    /// Last page of a continuous range (1-indexed, inclusive).
    #[serde(default)]
    pub end_page: Option<u32>,
    /// Individual pages to keep (1-indexed). Order and duplicates are ignored.
    #[serde(default)]
    pub pages: Option<Vec<u32>>,
}

impl SplitOptions {
    /// Checks the options without opening the PDF.
    pub fn validate(&self) -> Result<(), ToolError> {
        if let Some(pages) = &self.pages {
            if pages.is_empty() {
                return Err(ToolError::InvalidOptions(
                    "Select at least one page to extract.".to_string(),
                ));
            }
            if pages.len() > MAX_SELECTED_PAGES {
                return Err(ToolError::InvalidOptions(format!(
                    "Select at most {MAX_SELECTED_PAGES} pages."
                )));
            }
            if pages.contains(&0) {
                return Err(ToolError::InvalidOptions(
                    "Page numbers start at 1.".to_string(),
                ));
            }
            return Ok(());
        }

        match (self.start_page, self.end_page) {
            (Some(start), Some(end)) => {
                if start < 1 || end < start {
                    return Err(ToolError::InvalidOptions(
                        "start_page must be ≥ 1 and end_page must be ≥ start_page.".to_string(),
                    ));
                }
                Ok(())
            }
            _ => Err(ToolError::InvalidOptions(SPLIT_OPTIONS_HELP.to_string())),
        }
    }

    /// Name of the output file, e.g. `report_pages_1-3_5_7-9.pdf`.
    fn output_name(&self, stem: &str) -> String {
        match (&self.pages, self.start_page, self.end_page) {
            (Some(pages), _, _) => format!("{stem}_pages_{}.pdf", pages_label(pages)),
            (None, Some(start), Some(end)) => format!("{stem}_pages_{start}_{end}.pdf"),
            _ => format!("{stem}_pages.pdf"),
        }
    }
}

/// Short, file-name-safe description of a page selection.
///
/// `[1, 2, 3, 5, 7, 8, 9]` becomes `1-3_5_7-9`. Very long selections fall back
/// to a page count (`57_pages`) so the file name stays short.
fn pages_label(pages: &[u32]) -> String {
    let mut sorted = pages.to_vec();
    sorted.sort_unstable();
    sorted.dedup();

    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < sorted.len() {
        let start = sorted[i];
        let mut end = start;
        while i + 1 < sorted.len() && sorted[i + 1] == end + 1 {
            i += 1;
            end = sorted[i];
        }
        parts.push(if start == end {
            start.to_string()
        } else {
            format!("{start}-{end}")
        });
        i += 1;
    }

    let label = parts.join("_");
    if label.len() > 40 {
        format!("{}_pages", sorted.len())
    } else {
        label
    }
}

pub struct PdfSplit {
    meta: ToolMetadata,
    engine: PdfEngine,
}

impl Default for PdfSplit {
    fn default() -> Self {
        Self::new()
    }
}

impl PdfSplit {
    pub fn new() -> Self {
        Self {
            meta: ToolMetadata {
                id: "pdf.split".to_string(),
                name: "Split PDF".to_string(),
                description:
                    "Extract pages or page ranges (such as 1-3, 5, 7-9) from a PDF into a new file."
                        .to_string(),
                category: ToolCategory::Pdf,
                input_extensions: vec!["pdf".to_string()],
                output_extension: "pdf".to_string(),
                requires_engine: EngineKind::BuiltIn,
            },
            engine: PdfEngine::new(),
        }
    }
}

#[async_trait::async_trait]
impl Tool for PdfSplit {
    fn metadata(&self) -> &ToolMetadata {
        &self.meta
    }

    fn validate(&self, request: &JobRequest) -> Result<(), ToolError> {
        if request.input_files.is_empty() {
            return Err(ToolError::NoInputFiles);
        }
        if request.input_files.len() > 1 {
            return Err(ToolError::InvalidOptions(
                "PDF Split operates on one file at a time.".to_string(),
            ));
        }
        let opts = serde_json::from_value::<SplitOptions>(request.options.clone())
            .map_err(|_| ToolError::InvalidOptions(SPLIT_OPTIONS_HELP.to_string()))?;
        opts.validate()
    }

    async fn execute(
        &self,
        request: &JobRequest,
        progress: ProgressReporter,
        cancel: CancellationToken,
    ) -> Result<JobOutput, ToolError> {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }

        let opts: SplitOptions = serde_json::from_value(request.options.clone())
            .map_err(|e| ToolError::InvalidOptions(e.to_string()))?;
        opts.validate()?;

        progress.set_percent(10, Some("Loading PDF…"));

        let input = validate_input_path(&request.input_files[0])
            .map_err(|e| ToolError::ProcessingFailed(e.to_string()))?;

        let _fs_config = FsOutputConfig::from(&request.output_config);
        let stem = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("split");
        let output_name = opts.output_name(stem);
        let output = request.output_config.directory.join(&output_name);

        progress.set_percent(30, Some("Extracting pages…"));

        let result = match (&opts.pages, opts.start_page, opts.end_page) {
            (Some(pages), _, _) => self.engine.split_pages(&input, &output, pages),
            (None, Some(start), Some(end)) => self.engine.split(&input, &output, start, end),
            _ => return Err(ToolError::InvalidOptions(SPLIT_OPTIONS_HELP.to_string())),
        };
        result.map_err(|e| ToolError::ProcessingFailed(e.to_string()))?;

        progress.set_percent(100, None);

        Ok(JobOutput {
            output_files: vec![output],
            per_file_errors: vec![],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyfile_core::job::{JobRequest, OutputConfig};
    use anyfile_fs::NamingPattern;
    use serde_json::json;
    use std::path::PathBuf;

    fn split_request(options: serde_json::Value) -> JobRequest {
        JobRequest {
            tool_id: "pdf.split".to_string(),
            input_files: vec![PathBuf::from("report.pdf")],
            output_config: OutputConfig {
                directory: PathBuf::from("out"),
                overwrite: true,
                naming: NamingPattern::SameNameNewExtension,
            },
            options,
        }
    }

    fn options(value: serde_json::Value) -> SplitOptions {
        serde_json::from_value(value).expect("valid split options")
    }

    #[test]
    fn split_accepts_a_page_list() {
        let tool = PdfSplit::new();
        let request = split_request(json!({ "pages": [1, 2, 3, 5, 7, 8, 9] }));
        assert!(tool.validate(&request).is_ok());
    }

    #[test]
    fn split_still_accepts_a_continuous_range() {
        let tool = PdfSplit::new();
        let request = split_request(json!({ "start_page": 2, "end_page": 4 }));
        assert!(tool.validate(&request).is_ok());
    }

    #[test]
    fn split_rejects_bad_options() {
        let tool = PdfSplit::new();
        for bad in [
            json!(null),
            json!({}),
            json!({ "pages": [] }),
            json!({ "pages": [0, 2] }),
            json!({ "pages": [-1] }),
            json!({ "pages": "1-3" }),
            json!({ "start_page": 3 }),
            json!({ "end_page": 3 }),
            json!({ "start_page": 0, "end_page": 2 }),
            json!({ "start_page": 5, "end_page": 2 }),
        ] {
            let request = split_request(bad.clone());
            assert!(
                matches!(tool.validate(&request), Err(ToolError::InvalidOptions(_))),
                "options {bad} should be rejected"
            );
        }
    }

    #[test]
    fn split_rejects_too_many_pages() {
        let pages: Vec<u32> = (1..=(MAX_SELECTED_PAGES as u32 + 1)).collect();
        let request = split_request(json!({ "pages": pages }));
        assert!(PdfSplit::new().validate(&request).is_err());
    }

    #[test]
    fn split_requires_exactly_one_input_file() {
        let tool = PdfSplit::new();
        let mut request = split_request(json!({ "pages": [1] }));
        request.input_files.clear();
        assert!(tool.validate(&request).is_err());
        request.input_files = vec![PathBuf::from("a.pdf"), PathBuf::from("b.pdf")];
        assert!(tool.validate(&request).is_err());
    }

    #[test]
    fn pages_label_joins_runs_with_dashes() {
        assert_eq!(pages_label(&[1, 2, 3, 5, 7, 8, 9]), "1-3_5_7-9");
        assert_eq!(pages_label(&[4]), "4");
        assert_eq!(pages_label(&[9, 1, 1, 2]), "1-2_9");
    }

    #[test]
    fn pages_label_stays_short_for_long_selections() {
        let every_other_page: Vec<u32> = (1..=100).step_by(2).collect();
        assert_eq!(pages_label(&every_other_page), "50_pages");
    }

    #[test]
    fn output_name_matches_the_selection_kind() {
        assert_eq!(
            options(json!({ "pages": [1, 2, 3, 5] })).output_name("report"),
            "report_pages_1-3_5.pdf"
        );
        assert_eq!(
            options(json!({ "start_page": 2, "end_page": 4 })).output_name("report"),
            "report_pages_2_4.pdf"
        );
    }

    #[test]
    fn page_list_wins_over_a_range() {
        let opts = options(json!({ "pages": [7], "start_page": 1, "end_page": 2 }));
        assert!(opts.validate().is_ok());
        assert_eq!(opts.output_name("x"), "x_pages_7.pdf");
    }
}
