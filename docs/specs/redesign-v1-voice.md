# The voice engine: play, language, speed and ElevenLabs

**Status:** implemented on `redesign/v1-voice`, core and pill part · **Source:** decisions reu-3, reu-4 and reu-5; `R6.md` (R6-1, R6-6, R6-7, R6-9, R6-10, R6-11). The screens are units U1 and U4.

## Problem

The pill speaks only the replies of a pane, always with English voices and English phonemes. To hear anything else, the owner renders a whole call first. There is no speed for the pill, no second engine, and four modes for two needs.

## Goal

- One method plays a message, a card or an `@all` thread, by sentence, with the voice of each agent.
- The voice speaks the owner's language, at the owner's speed.
- ElevenLabs is a second engine. It is off by default, its key never leaks, and its failure never makes the voice silent.
- The pill has two controls: Dictate and Talk.
- Units U1 and U4 need no more work in the core.

## Non-goals

- The Play buttons (U1) and the ElevenLabs settings screen (U4).
- The removal of the call: see "The render of a call".
- Speech over the voice. There is no echo cancellation.
- The engine names `piper` and `chatterbox` stay valid in `voices.toml`, with a fallback to Kokoro and a note. An error would make the voice of an owner with an old file silent (R6-10 proposed to drop them).
- A choice of the local voice in the protocol. `voices.toml` holds it, and unit S1 moves it.

## Design

### Play

`voice.play {parts: [{agent, text}]}` takes the Markdown of the screen and returns `{play, sentences}` at once. For an `@all` thread, the client gives the answers in order, then the card with the agent `pm`.

1. The core cuts each part into plain sentences (`agentsi_voice::speech`) and sends `voice.speak` to the pill.
2. The pill renders one sentence at a time. The first one sounds while the next one renders. The first one has at most 120 characters, so its sound comes early. Each other one has at most 240.
3. The pill reports each state with `voice.report`, and the core sends it on as `voice.state`: one `starting`, one `playing` for each sentence, and exactly one of `done`, `stopped` and `failed`.

| Method | Use |
|---|---|
| `voice.stop {play?}` | Silence from the next buffer of the device (20 ms). The clients get `stopped` at once |
| `voice.skip {by: sentence\|part}` | To the next sentence, or to the next agent |
| `voice.speed {speed?}` | 0.75 to 2. Stored, and applied to the sound that plays |
| `voice.status` | What plays now, and whether a play can start: the pill, the model, `espeak-ng`, the language and the engine |

Rules, all in the core (`speech.rs`):

- One play at a time. A new one stops the old one first.
- `voice.play` answers `busy` during a dictation and while Talk runs. A dictation and a start of Talk stop a play.
- If the pill goes away, the play ends as `failed`, and a dictation or Talk that it left behind ends too.
- A play that the pill refuses, because it still writes down a dictation, ends as `stopped` with an `error`.
- The replies of Talk use the same path, with `terminal` set. Two replies of one terminal play one after the other.

### Speed

The output stream of the pill stretches the samples with WSOLA (`stretch.rs`), 15 ms at a time. So a change is heard at once, the pitch stays, and it works for each engine. At 1x the output is the input.

### Language

The `language` of the owner in the registry decides: English or Spanish. It selects the `espeak-ng` voice (`en-us`, `es-419`), the section of the lexicon, and the voice of each agent. For another language, the local voice speaks English, and `voice.status` says so in `language_note`. A call render uses the same language.

The Spanish lexicon gives about 100 English technical words the spelling that a Spanish speaker says.

The text rules: a block of code and a table are named once. A path is "a file" or "a path", a link is "a link", a commit is "a commit". A name in code is read as words: `read_loop()` is "read loop". Text below "On screen only" stays silent.

### ElevenLabs

- The core makes the requests, so the key never reaches the pill. For each sentence, the pill calls `voice.synthesize {play, part, sentence}`, at most two sentences ahead of the sound, because each one costs credits.
- API, from the reference read on 2026-12-28: `POST /v1/text-to-speech/{voice}?output_format=pcm_24000` with `text`, `model_id` and `language_code` (not for the multilingual models), `GET /v2/voices` with pages, `GET /v1/models`, `GET /v1/user/subscription`, header `xi-api-key`. No redirects, because one would take the key to another server.
- `elevenlabs.get`, `set`, `key.set`, `key.test`, `key.remove`, `voices`, `models` and `usage`. `get` has `text_leaves_machine: true` and `privacy`, the sentence for the screen.
- The default model is `eleven_flash_v2_5`: it speaks both languages, takes a language code and is fast.
- **A failure:** the local voice speaks the same sentence and the rest of the play. `voice.fallback {reason, message}` comes once for a play. The next play tries ElevenLabs again. If the owner turns the switch off during a play, the rest of it stays on the machine. One request takes at most 6 s.
- The usage is that of the whole account in its billing month. ElevenLabs gives no number for one program.

### The key

- It goes into the Secret Service of the desktop through `oo7`, which GPUI already builds with these features. So `Cargo.lock` gets no new package. A system with no keyring gets `<config>/agentsi/elevenlabs.key` with mode 0600.
- A keyring that is locked, fails or does not answer is an error, and never a reason to use the file. When the keyring is gone, a remove says that it can still hold the key.
- The core opens the keyring only for a play or for a call of the owner, never at its start. A play waits 2 s at most and never asks for a password. A call of the owner can ask, for 90 s at most.
- `voice.toml` says where the key is, and never holds it.
- Errors have a text of ours for each reason. None quotes an answer of ElevenLabs, a header or the params of a call.

### Dictate and Talk

Dictation keeps its key, in both forms, and Talk (conversation mode) keeps its key. These go: `voice.mode`, `voice.session`, `agentsi voice`, the skill `/agentsi:voice`, `Ctrl+Shift+M` and the menu entry.

### The render of a call

It stays, because three present screens need it. **Unit U1 removes it with them:** `agency/src/call/`, `core/src/methods/call.rs`, `proto/src/call_api.rs` (move `encode_pcm` and `decode_pcm` first), `app/src/screens/call.rs` and `call/player.rs` (move the output that `chime.rs` uses first), `minutes_list.rs`, "Make the call" in `minute.rs`, the call in `meeting.rs`, `agentsi render`, `meet --audio`, and the crates `ogg`, `opusic-sys` and `matroska-demuxer`. The feature `tts` of `agentsi-core` goes too, once `voice.status` finds `espeak-ng` by itself. The script in the synthesis prompt (R6-6) belongs to unit M1.

## For the screens

- **U1:** call `voice.play` and keep the id. Draw from `voice.state`, and read `voice.status` when the app connects. Esc calls `voice.stop`. When `voice.status` says `local_voice: false`, offer `models.download {id: "kokoro"}`. Show `voice.fallback.message` once.
- **U4:** show `privacy` next to the switch. Read `elevenlabs.get` again on `voice.settings`. `elevenlabs.key.test {key}` tests a key before `key.set` stores it.

## Acceptance criteria

- [x] The first sentence sounds before the last one renders, and each part has the voice of its agent.
- [x] A stop gives silence in the next buffer and `stopped` at once. A skip drops the sentences that did not render yet.
- [x] A new play, a dictation and Talk each stop a play. A play during a dictation or Talk is refused.
- [x] The speed survives a restart of the core, and changes a sound that plays. At 0.75x to 2x, the pitch of three test tones moves less than 3%.
- [x] A Spanish owner gets Spanish phonemes and the three Spanish voices.
- [x] Code, tables, paths and links are never read out.
- [x] ElevenLabs is off by default, and no request leaves the machine then.
- [x] The key can be set, tested, replaced and removed. The file has mode 0600.
- [x] The key is in no database, backup, log, error, event or answer, also when the server repeats it in its errors and when a client sends malformed params.
- [x] No network, a bad key, no credits, a broken server and a locked keyring each give the same sentence to the local voice, and one event.
- [x] A locked keyring does not delay the start of the core.
- [x] The keys of Dictate and Talk work as before.
- [x] The new dependency passes `deny.toml`.
- [ ] A real account at ElevenLabs. No key was at hand: the tests use a fake server on this machine.
- [ ] The owner's ear for the three Spanish voices (R6-10), and the time to the first sound on the owner's machine.
