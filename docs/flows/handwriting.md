# Handwriting

OneNote takes handwriting only with a new page. Page 2 is that new page. Page 1 is the one before; only when page 2 is complete, and nobody else changed page 1, does it get a title that says it was replaced.

```mermaid
sequenceDiagram
    participant P0 as OpenNote
    participant P1 as OneNote
    Note over P0: the user writes on page 1
    P0->>P1: GET page 1
    P1-->>P0: 200
    P0->>P1: GET page 1 / content
    P1-->>P0: 200
    Note over P0: new page: 2 strokes, 0 words, 0 of 0 files and<br/>pictures
    P0->>P1: POST section 1 / pages
    P1-->>P0: 201
    P0->>P1: GET page 2
    P1-->>P0: 200
    P0->>P1: GET page 2 / content
    P1-->>P0: 200
    P0->>P1: GET page 1
    P1-->>P0: 200
    P0->>P1: GET page 1 / content
    P1-->>P0: 200
    Note over P0: page 2: complete, date 1
    P0->>P1: PATCH page 1 / content
    P1-->>P0: 204
    Note over P0: page 1 stays for 30 days, with its history
```
