# Project: meeting capture -> live transcript with speaker labels (macOS)

## Scope (only this)
Capture mic + meeting-app audio, transcribe live, label speakers.
Fork of SamScribe (MIT). Out of scope: summaries, search, export, consent UI,
overlay, hotkeys, Windows.

## Stack
Swift 6, SwiftUI, SwiftData, macOS 14+ (prefer macOS 15 for FluidAudio models),
Xcode 16+.
FluidAudio (SPM, Apache-2.0): ASR, VAD, diarization, echo removal.
ScreenCaptureKit per-process capture (existing SamScribe code).
PipelineCore: local Swift package, portable, no Apple imports, no FluidAudio.

## Environment (important)
Dev machine is Linux. Xcode, ScreenCaptureKit, AVFoundation, CoreML, SwiftUI,
SwiftData and FluidAudio do NOT build or run here. The app is built and tested
on a Mac by someone else (the tester); CI on a macOS runner catches compile
errors.
- Everything verifiable on Linux lives in PipelineCore/. `swift test
  --package-path PipelineCore` must pass here.
- Code touching Apple frameworks or FluidAudio stays outside PipelineCore,
  behind its protocols (StreamingASR, StreamingDiarizer, EchoCanceller,
  AudioSource), inside #if os(macOS).
- You cannot compile macOS code. Write it conservatively and thin. Never call
  it verified; label it "UNVERIFIED (macOS)" in reports.
- macOS verification comes from CI (macOS runner) and tester reports. Treat
  CI compiler output as the real compiler.
- Do not hand-edit project.pbxproj. Prefer editing existing files and adding
  code to local packages; list any Xcode wiring a human must do.
- To read FluidAudio docs/signatures, git clone it into reference/ (gitignored).
  Never make it a dependency of PipelineCore.

## Existing architecture (keep)
AudioManager -> AudioInput (mic), ApplicationAudio (per-process),
AudioMonitor, AudioProcess -> Transcriber -> TranscriptionsStore /
SpeakerManager -> SwiftData. Capture code works; change only what a task needs.
New pipeline logic goes in PipelineCore.

## Target pipeline
mic --(echo removal, reference = remote)--> ASR(mic) --> speaker "You"
meeting apps --sum--> remote track --> ASR(remote) + LS-EEND diarizer
   --> merge by time overlap --> "Speaker N"
- All audio 16 kHz mono Float32.
- Clock = per-channel sample index, not wall time.
- Never mix mic and remote before ASR.

## Rules
- Do not guess FluidAudio APIs. Read reference/FluidAudio/Documentation/
  (ASR/GettingStarted.md, Diarization/GettingStarted.md,
  Enhancement/LocalVQE.md) and Sources/. If something named here does not
  exist, stop and report.
- No new network calls (FluidAudio's model download is the only one).
- Audio work on actors, UI on MainActor, @Sendable callbacks.
- Anything beta (echo removal) sits behind a feature flag.
- Each step must pass `swift test --package-path PipelineCore` here. The
  macOS build is checked by CI, not by you; do not mark a macOS step done
  until CI is green.
- Keep #if os(macOS) out of PipelineCore. Adapters implement protocols defined
  in PipelineCore; core logic must not branch on platform.
- PipelineCore must not depend on anything that does not build on Linux.
- One small commit per step.
- Mark unknowns TODO(verify) and list them in your report.

## Verification truth
- Linux: `swift test --package-path PipelineCore` (you run this).
- macOS compile: GitHub Actions job on a macOS runner (you read the result;
  you cannot fix it by compiling locally).
- macOS runtime: tester only (live capture, real calls, permissions, echo
  clip). Never claim a macOS behavior is verified from Linux.