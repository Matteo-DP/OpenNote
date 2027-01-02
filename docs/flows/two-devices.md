# Two devices write on the same page

With our own server. Each device sends only its own changes and then asks for what is new since the last time. In the application the second request waits at the server until there is news.

```mermaid
sequenceDiagram
    participant P0 as Laptop
    participant P1 as Tablet
    participant P2 as Our server
    Note over P0: the user edits page 1
    Note over P1: the user edits page 1
    P0->>P2: POST changes
    P2-->>P0: 200
    P0->>P2: GET changes
    P2-->>P0: 200
    P1->>P2: POST changes
    P2-->>P1: 200
    P1->>P2: GET changes
    P2-->>P1: 200
    P0->>P2: GET changes
    P2-->>P0: 200
    Note over P0: has both strokes
    Note over P1: has both strokes
```
