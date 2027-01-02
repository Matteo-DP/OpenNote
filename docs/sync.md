# Sync with the OpenNote server

How notebooks in OpenNote stay the same on several devices, and the protocol for writing another client. Setting up a server is
in [server.md](server.md), the stored format in [storage.md](storage.md). OneNote notebooks work differently:
[onenote-sync.md](onenote-sync.md). A notebook uses one backend, never both, and one app can use both at once.

The types are in `crates/core/src/wire.rs` and `records.rs`. A client in Rust can use `opennote-core` without its feature `desktop`.

## In short

1. An edit is compared with the page before it, and only the records that differ are saved, marked as not sent.
2. The thread `own-send` sends them at once, up to 500 or 4 MB in a request.
3. The server gives each a number, `rev`, and wakes the devices that wait for news.
4. On the other devices the thread `own-news` receives them, merges them record by record, and the open page is updated.

Without a connection, step 1 goes on and the rest waits. Attempts are repeated after 1, 2, 5, 15 and then every 30 seconds.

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
- Ids of nodes and pages start with `own:`. The server refuses others, and devices ignore them: pages of OneNote are in the
  same tables, and a server must not be able to change those.
- `ord` is its place among its neighbours, compared as text. There is always room between two, so moving one thing
  changes one record (`order.rs`). It is eight digits `0-9a-f`, then any number of `0-9a-z` that do not end in `0`.
- `rev` is given by the server: the next number in one sequence for all records. Clocks of devices play no part.
- What is removed stays as a record with `gone`, so that other devices learn about it.
- A list is one `unit`. Two devices that change different lines of one list at the same time therefore conflict.
- Pictures and files are kept apart, and are named `opennote:<sha256>`.
- What `value` holds for each kind is in [storage.md](storage.md#records).

## Requests

As a diagram: [two devices write on the same page](flows/two-devices.md).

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

An answer with news holds up to 2000 records or about 8 MB. If `more` is true, ask again at once from `cursor`. Errors are 400
for a request that was not understood or a record that is not sound, 401 for an unknown token, 404 for a missing file and 413 for one over 1 GB.

## What a device remembers

For each record: `rev`, the version both sides last agreed on (`base`), the version that is on its way (`sent`), and whether there
are newer edits (`dirty`). For the server: its name, and `cursor`, the last number received.

What is on its way is sent again unchanged until the server has answered, also after a restart. If the answer was lost, the
server finds the same content already there and just returns its number.

If `server` in the hello is not the name seen before, the server was replaced or restored. Then forget all `rev`s, read from
0, and send what differs.

## Records that cannot be read

The server checks names and places, and that a `value` is an object, or `null` for a removed `unit` or `stroke`. It does not
check what is in it, because devices can be newer than the server. So a device can get a record that it cannot read. It sets
that aside in `own_state` under `unread:`, says so, and goes on with the rest. Another build of OpenNote tries them again,
once, in the thread `own-news`. `build.rs` names a build by a hash of the sources of `opennote-core`; the last to try is in
`own_state` as `read-by`. Until that works, its own edits of the same record are not sent, because they would write over what
it did not understand.

## When two devices changed the same

The server only refuses a change whose `base` is old. The device then decides (`records::resolve`):

| | |
|---|---|
| Different strokes or paragraphs | no conflict at all |
| The same paragraph, list or table | the server's stays, ours is added after it |
| Removed on one side, changed on the other | the change stays |
| The same stroke, place or title | the last to arrive wins |
| A section was deleted while a page was added to it | the section comes back |

Before a conflict is merged, the device keeps its own state of the page as a version.

## Speed

Devices send at once after an edit and always have one request for news open. In the test `live`, with both devices and the
server on one computer, a stroke saved on one is stored on the other after 1.8 ms (median). Over a network, add its delay.
