# The same paragraph changed on both sides

OpenNote reads the page right before it sends, and so sees what the other app did. Theirs stays, and ours is added after it.

```mermaid
sequenceDiagram
    participant P0 as OpenNote
    participant P1 as Another app
    participant P2 as OneNote
    Note over P0: the user edits page 1
    P1->>P2: changes page 1
    P0->>P2: GET page 1 / content
    P2-->>P0: 200
    Note over P0: page 1: 1 changes: insert a
    P0->>P2: PATCH page 1 / content
    P2-->>P0: 204
    P0->>P2: GET page 1 / content
    P2-->>P0: 200
    Note over P0: page 1: complete, date
    Note over P0: both versions of the paragraph are on the page
```
