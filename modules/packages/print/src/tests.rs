use super::*;

#[test]
fn paginated_pdf_export_emits_valid_pdf14_structure() {
    schema().validate().unwrap();
    let pdf =
        export_paginated_pdf(&["Page One (Hello)", "Page Two"], PageSizePt::US_LETTER).unwrap();
    let text = String::from_utf8(pdf).unwrap();
    assert!(text.starts_with("%PDF-1.4\n"));
    assert!(text.contains("/Count 2"));
    assert!(text.contains("Page One \\(Hello\\)"));
    assert!(text.contains("xref\n"));
    assert!(text.ends_with("%%EOF\n"));
}

#[test]
fn seeded_refuses_empty_document_and_tiny_page_size() {
    assert_eq!(
        export_paginated_pdf(&[], PageSizePt::A4),
        Err(PrintError::EmptyDocument)
    );
    assert_eq!(
        export_paginated_pdf(
            &["hi"],
            PageSizePt {
                width_pt: 10,
                height_pt: 10
            }
        ),
        Err(PrintError::InvalidPageSize)
    );
}
