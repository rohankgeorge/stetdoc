`relink` points links to a new address in one step. It reads the document, finds every link whose address is OLD, and
points each to NEW as tracked changes in one edit, all or nothing. The link's text is deleted from the old link and
inserted again in a new one, so Accept keeps the new address and Reject the old. OLD matches an address as Word writes
it or as a path: `%20` and a space are the same, so are `\` and `/`, a `file:///` prefix or none, and a drive letter in
either case. NEW is written as Word writes a link: a web address as given, an absolute path as a `file:///` address, and
a path relative to the document's folder with forward slashes and `%20` for a space. Each OLD must be linked once, as
`replace` counts text: `--all` points every link to it, and `--expect N` does only when there are exactly N.

```console
$ stetdoc relink links.docx "Drafts/request (draft 1).docx" "Drafts/request (draft 2).docx" --all -o edited.docx --author "Jane Doe"
relink "Drafts/request (draft 1).docx" to "Drafts/request%20(draft%202).docx": 2 links, in 2 blocks: p1, p3
warning link_target_missing: Drafts/request%20(draft%202).docx names [CWD]/Drafts/request (draft 2).docx, which is not there now. The links point to it all the same.
applied 2 operations, tracked as Jane Doe 2026-10-06T09:30:00Z. base c95fb5ca7092aa72:0:c95fb5ca7092aa72
0 link p1: deletion #0, insertion #1
1 link p3: deletion #2, insertion #3
p1 Request: {link "Drafts/request%20(draft%201).docx"}{--the information request--}{#0 JD}{/link}{link "Drafts/request%20(draft%202).docx"}{++the information request++}{#1 JD}{/link}
p3 Annexure: {link "Drafts/request%20(draft%201).docx"}{--the request, Part C--}{#2 JD}{/link}{link "Drafts/request%20(draft%202).docx"}{++the request, Part C++}{#3 JD}{/link}
validated 2 units: no problems, and this file needs no separate check.
wrote edited.docx

```

A NEW that names a file is looked for, a relative one from the folder the document is written to. One that is not there
is the warning `link_target_missing`, not a refusal, because a document is often linked before its target is in place.

An address that no link has is refused, nothing is written, and the refusal lists the addresses there are.

```console
$ stetdoc relink links.docx "Drafts/request (draft 3).docx" "Drafts/request (draft 4).docx" -o edited.docx --author "Jane Doe"
? 3
error[not_found]: no link in the document points to "Drafts/request (draft 3).docx". The links in the document point to:
  p1 "the information request" -> Drafts/request%20(draft%201).docx
  p2 "the regulator's page" -> https://example.com/guidance
  p3 "the request, Part C" -> Drafts/request%20(draft%201).docx
next: Nothing was applied. Give OLD as one of the addresses listed (stetdoc view FILE shows each link), or widen --range or --clause.

```

To put a link on text, point one link at a bookmark, or take a link off and keep its text, use `edit` with the `link`
operation.
