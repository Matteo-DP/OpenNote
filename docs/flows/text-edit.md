# A text edit

Text is changed in place. OpenNote reads the page first, so that it sends only what differs, and afterwards, to see that the change arrived.

```mermaid
sequenceDiagram
    participant P0 as OpenNote
    participant P1 as OneNote
    Note over P0: the user edits page 1
    P0->>P1: GET page 1 / content
    P1-->>P0: 200
    Note over P0: page 1: 1 changes: replace a
    P0->>P1: PATCH page 1 / content
    P1-->>P0: 204
    P0->>P1: GET page 1 / content
    P1-->>P0: 200
    Note over P0: page 1: complete, date
```
