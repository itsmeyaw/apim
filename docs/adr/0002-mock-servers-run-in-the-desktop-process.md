# Mock servers run inside the desktop process

The desktop app runs every mock server in its own process, using the same `server` crate as the CLI. One child process per environment would isolate crashes, but it costs memory for each environment, and low memory use is a main goal of this project. A fault in a mock server must therefore be returned as an error, never as a panic, because a crash also closes the window.
