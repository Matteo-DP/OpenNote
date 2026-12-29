# How OpenNote's own notebooks are synced

For whoever writes another client, such as one for a tablet. Setting up a server is in [server.md](server.md). The types
are in `crates/core/src/wire.rs` and `records.rs`; a client in Rust can use `opennote-core` without its feature `desktop`.

## Records

A page is not sent as a whole. It is made of records:

    {"page":"own:…","kind":"stroke","id":"…","ord":"80000000","value":{…},"gone":false,"rev":17,"at":1790000000}

| Kind | One for each |
|---|---|
| `node` | notebook, section group or section: name, what it is, parent |
| `page` | page: title, section, level, date |
| `item` | thing on a page, such as a text box: place and size |
| `unit` | paragraph, list or table |
| `stroke` | pen stroke |

- `page`, `kind` and `id` together name a record. Ids are random, and made by the device.
- `ord` is its place among its neighbours, compared as text. There is always room between two, so moving one thing
  changes one record (`order.rs`).
- `rev` is given by the server: the next number in one sequence for all records. Clocks of devices play no part.
- What is removed stays as a record with `gone`, so that other devices learn about it.
- A list is one `unit`. Two devices that change different lines of one list at the same time therefore conflict.
- Pictures and files are kept apart, and are named `opennote:<sha256>`.

## Requests

All need `Authorization: Bearer <token>`. Changes may be packed with gzip, up to 32 MB unpacked.

| Request | |
|---|---|
| `GET /v1/hello` | version of the protocol, name of the server's data, number of the last change |
| `POST /v1/changes` | `{"changes":[{"record":{…},"base":12}]}`; `base` is the `rev` that was changed, 0 for something new |
| `GET /v1/changes?since=N&wait=S` | records after N. With nothing new it answers when something comes, or after S seconds (at most 55) |
| `PUT /v1/files/<sha256>` | send a file. The server checks the hash |
| `GET /v1/files/<sha256>` | get it |

The answer to a push has one result for each change: its new `rev`, or in `conflict` the record the server has instead.
A push is stored as a whole or not at all. Sending the same again is harmless, so after a lost answer just repeat it.
Send files before the records that use them.

If `server` in the hello is not the name seen before, the server was replaced or restored. Then forget all `rev`s, read from
0, and send what differs.

## When two devices changed the same

The server only refuses a change whose `base` is old. The device then decides (`records::resolve`):

| | |
|---|---|
| Different strokes or paragraphs | no conflict at all |
| The same paragraph or table | the server's stays, ours is added after it |
| Removed on one side, changed on the other | the change stays |
| The same stroke, place or title | the last to arrive wins |
| A section was deleted while a page was added to it | the section comes back |

Devices send at once after an edit and always have one request for news open. In the tests a stroke that was saved on
one device is stored on another about 3 ms later, on one computer. Over the internet, add the delay of the connection.
