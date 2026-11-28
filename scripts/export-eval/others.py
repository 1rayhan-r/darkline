"""Run PyMuPDF4LLM (legacy, heuristic mode) and Docling (CPU, no OCR) on one file, when this
Python has them; outputs go to OTHERS/<tool>/<doc>.md and timings to the TSV.

usage: python -I others.py FILE PAGES DOC OTHERS TIMINGS
"""
import os, sys, time

path, pages, doc, others, timings = sys.argv[1:6]

def page_list(n):
    if pages == "all":
        return list(range(n))
    a, b = pages.split("-")
    return list(range(int(a) - 1, int(b)))

def log(tool, secs):
    with open(timings, "a") as f:
        f.write(f"{tool}\t{doc}\t{pages}\t{secs}\n")

try:
    import pymupdf, pymupdf4llm
    if hasattr(pymupdf4llm, "use_layout"):
        pymupdf4llm.use_layout(False)
    n = pymupdf.open(path).page_count
    t = time.time()
    md = pymupdf4llm.to_markdown(path, pages=page_list(n), write_images=False, show_progress=False)
    log("pymupdf4llm-legacy", time.time() - t)
    os.makedirs(f"{others}/pymupdf4llm-legacy", exist_ok=True)
    open(f"{others}/pymupdf4llm-legacy/{doc}.md", "w").write(md)
except ImportError:
    pass

try:
    from docling.datamodel.base_models import InputFormat
    from docling.datamodel.pipeline_options import PdfPipelineOptions, AcceleratorOptions, AcceleratorDevice
    from docling.document_converter import DocumentConverter, PdfFormatOption
    opts = PdfPipelineOptions()
    opts.do_ocr = False
    opts.accelerator_options = AcceleratorOptions(num_threads=16, device=AcceleratorDevice.CPU)
    conv = DocumentConverter(format_options={InputFormat.PDF: PdfFormatOption(pipeline_options=opts)})
    kw = {}
    if pages != "all":
        a, b = pages.split("-")
        kw["page_range"] = (int(a), int(b))
    t = time.time()
    res = conv.convert(path, **kw)
    log("docling", time.time() - t)
    os.makedirs(f"{others}/docling", exist_ok=True)
    open(f"{others}/docling/{doc}.md", "w").write(res.document.export_to_markdown())
except ImportError:
    pass
