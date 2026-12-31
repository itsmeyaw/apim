# API Mocking

Lets a developer describe a fake HTTP API in a file and run it locally, from a desktop app or a command line.

## Language

### Describing a mock

**Environment**:
One mock API: its address, settings, **Routes**, **Data Buckets** and **Callbacks**.
_Avoid_: Project, workspace, collection, mock

**Environment File**:
The JSON file that stores exactly one **Environment**, in the format Mockoon also reads and writes.
_Avoid_: Data file, config file

**Folder**:
A named group of **Routes** and other **Folders** that only organises the list and never changes a path.
_Avoid_: Group, directory

**Route**:
An entry in an **Environment** that says which incoming requests it matches and holds the **Responses** it can give.
_Avoid_: Endpoint, path, handler

**CRUD Route**:
A **Route** that offers create, read, update and delete operations over one **Data Bucket**.
_Avoid_: Resource route, REST route

**WebSocket Route**:
A **Route** that accepts a WebSocket connection instead of answering a single HTTP request.
_Avoid_: Socket, stream

**Response**:
One possible answer of a **Route**: status, headers, body and the **Rules** that select it.
_Avoid_: Reply, example, scenario

**Default Response**:
The **Response** a **Route** gives when no other **Response** is selected by its **Rules**.
_Avoid_: Fallback response

**Rule**:
A condition on the incoming request or stored data that helps select a **Response**.
_Avoid_: Matcher, filter, condition

**Data Bucket**:
Named data owned by an **Environment**, shared by its **Routes** and kept in memory while the **Mock Server** runs.
_Avoid_: Database, store, fixture

**Callback**:
An outgoing HTTP request defined in an **Environment** and sent after a **Response** that refers to it.
_Avoid_: Webhook, hook

**Template**:
Text with placeholders that is filled in for each request, using **Helpers**.
_Avoid_: Script, expression

**Helper**:
A named function that a **Template** can call.
_Avoid_: Macro, filter, function

### Running a mock

**Mock Server**:
A running instance of one **Environment** that listens on its port.
_Avoid_: Service, instance

**Proxy Mode**:
The **Environment** setting that forwards requests matching no **Route** to another server.
_Avoid_: Passthrough, fallback

**Transaction**:
The record of one request received by a **Mock Server** and the answer it gave.
_Avoid_: Log entry, call, exchange

**Known Difference**:
A published case where a **Mock Server** deliberately answers differently from Mockoon.
_Avoid_: Bug, limitation, incompatibility

**Admin API**:
The HTTP interface a **Mock Server** offers for inspecting and changing its own running state.
_Avoid_: Management API, control API
