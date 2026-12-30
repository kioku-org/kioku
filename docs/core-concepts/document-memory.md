---
title: "Document Memory"
description: "Upload PDFs and make them searchable alongside your meeting transcripts."
---

Document memory lets you upload documents — PDF, DOCX, PPTX, TXT, or MD files: reports, specs, notes — so they're indexed in the same knowledge base as your meeting transcripts and searchable by semantic meaning.

## Upload

<Note>
  The dashboard has no document-upload UI yet (tracked in issue [#44](https://github.com/kioku-org/kioku/issues/44)) — use the REST API, CLI, or an MCP client.
</Note>

### REST API

```bash
curl -X POST http://localhost:9100/knowledge/documents \
  -H "Authorization: Bearer $TOKEN" \
  -F "file=@report.pdf"
```

### CLI

```bash
kioku docs ./report.pdf
```

Processing is asynchronous — text extraction, chunking, and embedding happen on the server after upload returns.

## How It's Indexed

```mermaid
flowchart LR
    A[PDF upload] --> B[pdf-extract\ntext extraction]
    B --> C[chunking]
    C --> D[Ollama embed\nnomic-embed-text-v2-moe]
    D --> E[pgvector store]
```

Each chunk is stored with:
- Document ID and filename
- Chunk index and text
- Embedding vector (256–768 dimensions, `nomic-embed-text-v2-moe`)
- Workspace ID (for multi-tenant isolation)

## Search

Documents and meetings are searched together in a single query:

```bash
curl -X POST http://localhost:9100/knowledge/search \
  -H "Authorization: Bearer $TOKEN" \
  -d '{"query": "Q3 revenue projections", "limit": 5}'
```

A result tagged `chunk_type: pdf_document` (or `docx_document`/`pptx_document`/`text_document`) came from an uploaded file; `chunk_type: transcript` came from a meeting.

## List and Delete

```bash
# List
kioku docs

# Delete (removes document + all its embeddings from pgvector)
kioku docs --delete doc-1
```

Deletion is immediate and permanent — the document and all its vector embeddings are removed.
