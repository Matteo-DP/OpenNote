# Handwriting, with replaced pages in a section of their own

As [without that section](handwriting.md), but page 1 is then copied to the section “Replaced” as page 3. Page 1 is deleted only when page 3 is complete.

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
    P0->>P1: POST notebook 1 / sections
    P1-->>P0: 201
    Note over P0: page 2: complete, date 1
    P0->>P1: GET page 1
    P1-->>P0: 200
    P0->>P1: GET page 1 / content
    P1-->>P0: 200
    Note over P0: new page: 1 strokes, 0 words, 0 of 0 files and<br/>pictures
    P0->>P1: POST section 2 / pages
    P1-->>P0: 201
    P0->>P1: GET page 3
    P1-->>P0: 200
    P0->>P1: GET page 3 / content
    P1-->>P0: 200
    P0->>P1: GET page 1
    P1-->>P0: 200
    P0->>P1: GET page 1 / content
    P1-->>P0: 200
    P0->>P1: DELETE page 1
    P1-->>P0: 204
    Note over P0: page 3: complete, date 1
    P0->>P1: GET notebooks
    P1-->>P0: 200
    P0->>P1: GET group 1 / sectionGroups
    P1-->>P0: 200
    P0->>P1: GET group 2 / sectionGroups
    P1-->>P0: 200
    P0->>P1: GET section 2 / pages
    P1-->>P0: 200
    Note over P0: page 3 is the copy, in the section Replaced
```
