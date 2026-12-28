# Voices

AgentSI speaks messages and replies, and renders a call, with a text-to-speech model. The repo ships no model weights. The user downloads them.

License readings here are not legal advice. Each source link was checked on 2026-10-21.

## Default: Kokoro, English and Spanish

The file `crates/agentsi-voice/voices.toml` maps the five roles to Kokoro voices. The programs hold a copy of it.

The language of the owner in the registry selects the column.

| Role | English | Spanish |
|---|---|---|
| pm | `af_heart` | `ef_dora` |
| dev | `am_adam` | `em_alex` |
| social | `af_sarah` | `ef_dora` |
| qa | `am_puck` | `em_santa` |
| scout | `af_aoede` | `em_alex` |

Kokoro has only these three Spanish voices. The accent is Latin American (`es-419` of `espeak-ng`). The model card gives them no grade. The lexicon says English technical words as a Spanish speaker does, for example "deploy" as "deplói".

The five English voices scored best in a blind listening test of 12 Kokoro English voices, on 2026-10-21. The model card gives its own grades, which are estimates.

Kokoro runs on a CPU. To download the model, open Settings, section "Voice", and press Download. `agentsi doctor` checks the model and the `espeak-ng` program.

| Part | License | Source |
|---|---|---|
| Model `hexgrad/Kokoro-82M` | Apache-2.0 | https://huggingface.co/hexgrad/Kokoro-82M |
| ONNX export `speaches-ai/Kokoro-82M-v1.0-ONNX` | no license stated on its page | https://huggingface.co/speaches-ai/Kokoro-82M-v1.0-ONNX |
| Program `espeak-ng` | GPL-3.0-or-later | https://github.com/espeak-ng/espeak-ng |

Notes:

- Kokoro trained on audio that includes two attribution sets: SIWIS (CC BY 4.0) and Koniwa tnc (CC BY 3.0). `NOTICE` carries the credits.
- `espeak-ng` gives the phonemes. It runs as a separate program that you install. No AgentSI program links it or ships it.

## Speech in: Parakeet

The desktop app turns speech into text with NVIDIA Parakeet TDT 0.6B v3, in the int8 ONNX export of istupakov. The model is multilingual (25 European languages, including English and Spanish).

| Part | License | Source |
|---|---|---|
| Model `nvidia/parakeet-tdt-0.6b-v3` | CC BY 4.0 | https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3 |
| ONNX export `istupakov/parakeet-tdt-0.6b-v3-onnx` | CC BY 4.0 | https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx |
| ONNX Runtime and `ort` | MIT, and MIT or Apache-2.0 | https://github.com/microsoft/onnxruntime |

CC BY 4.0 allows commercial use and changes. It asks for credit and a link to the license, which `NOTICE` gives. The repo ships no weights. The settings screen downloads the files, and each file has a pinned SHA-256 in `crates/agentsi-models/models.toml`.

The model runs on a CPU. Audio never leaves the machine. The app keeps no recording: the pill holds the samples in memory until the text is ready, then drops them.

The model mishears product names, for example "Agent C" for "AgentSI". The vocabulary fixes the names that you add. The settings screen edits it.

## Change a voice

1. Open Settings, section "Voice", and choose a voice beside the name of the agent. The play button speaks a sample. Or run `agentsi settings set voices.roles.dev kokoro:am_puck`. The name after `voices.roles.` is a role. The voices are in the file `voices-v1.0.bin` of the model, and the model page lists their names.
2. `voices.roles` holds the English voices. For the Spanish ones, use `voices.es.roles.dev`. Each language that you do not change keeps the built-in voices.
3. To change how a word sounds, run `agentsi settings set lexicon.en.softmax "soft max"`, or `lexicon.es.` for Spanish. The language of the owner selects the list.
4. `agentsi settings get voices.roles` prints the voices in use. `agentsi settings set voices.roles --default` brings the built-in ones back.

The first start of version 0.3.0 takes the values of a `voices.toml` and a `lexicon.toml` in the old data folder.

The local voice is Kokoro only. An old `voices.toml` can name a `piper:` or a `chatterbox:` voice. The pill then speaks with the default Kokoro voice, and Settings says so.

## ElevenLabs

ElevenLabs is a second engine for speech out, with your own account and key. It is off until you turn it on. AgentSI uses its public API (<https://elevenlabs.io/docs/api-reference>) and ships nothing of it. The terms and the prices are those of ElevenLabs.

- The key goes into the keyring of your system. A system with no keyring gets the file `elevenlabs.key` in the config folder, which only you can read. The key is never in the database or in a backup.
- If ElevenLabs does not answer, Kokoro speaks the same sentence, and AgentSI says why.

## Privacy

The speech models run on your machine. They send no text and no audio.

**With ElevenLabs on, the text of each message that you play, and of each reply in Talk, leaves your machine and goes to elevenlabs.io.** Your voice and your dictations never do.
