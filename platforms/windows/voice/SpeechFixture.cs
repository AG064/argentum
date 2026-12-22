// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064
using System.Speech.Synthesis;

// Test only: generates speech from a fixed public phrase, never captures audio.
internal static class SpeechFixture {
    public static void Main(string[] args) {
        using (var voice = new SpeechSynthesizer()) {
            voice.SetOutputToWaveFile(args[0]);
            voice.Speak("The quick brown fox.");
        }
    }
}
