# A replaced page after 30 days

OpenNote reads the page once more, and deletes it only if it is still as OpenNote left it. If someone changed it, it becomes an ordinary page again.

```mermaid
sequenceDiagram
    participant P0 as OpenNote
    participant P1 as OneNote
    Note over P0: 31 days pass
    P0->>P1: GET notebooks
    P1-->>P0: 200
    P0->>P1: GET group 1 / sectionGroups
    P1-->>P0: 200
    P0->>P1: GET group 2 / sectionGroups
    P1-->>P0: 200
    P0->>P1: GET page 1
    P1-->>P0: 200
    P0->>P1: GET page 1 / content
    P1-->>P0: 200
    P0->>P1: DELETE page 1
    P1-->>P0: 204
```
