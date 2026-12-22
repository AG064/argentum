// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064
using System;
using System.IO;
using System.Globalization;
using System.Linq;
using System.Speech.Recognition;
using System.Threading.Tasks;
using System.Windows.Forms;

internal static class VoiceDraft
{
    const string Name = "Argentum voice draft";
    const int TimeoutSeconds = 12;

    // Reject remote paths before looking up the file, including mapped drives
    // and directory junctions. Only a file selected by the operator is read.
    static string LocalWave(string argument)
    {
        if (String.IsNullOrWhiteSpace(argument) ||
            argument.Replace('/', '\\').StartsWith(@"\\", StringComparison.Ordinal))
            throw new InvalidDataException("Choose a local WAV file.");
        string path = Path.GetFullPath(argument);
        string root = Path.GetPathRoot(path);
        if (root.Length != 3 || root[1] != ':' || new DriveInfo(root).DriveType == DriveType.Network ||
            path.Substring(2).Contains(":") ||
            !String.Equals(Path.GetExtension(path), ".wav", StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("Choose a local WAV file.");
        string walk = root;
        foreach (string part in path.Substring(root.Length).Split(Path.DirectorySeparatorChar))
        {
            walk = Path.Combine(walk, part);
            if ((File.GetAttributes(walk) & FileAttributes.ReparsePoint) != 0)
                throw new InvalidDataException("Redirected file paths are not supported.");
        }
        long size = new FileInfo(path).Length;
        if (size < 44 || size > 12 * 1024 * 1024)
            throw new InvalidDataException("Choose a WAV between 44 bytes and 12 MiB.");
        return path;
    }

    static string Recognize(string wave)
    {
        var engines = SpeechRecognitionEngine.InstalledRecognizers();
        var engine = engines.FirstOrDefault(e => e.Culture.Equals(CultureInfo.CurrentUICulture)) ??
                     engines.FirstOrDefault();
        if (engine == null) throw new InvalidOperationException("No Windows desktop speech recognizer is installed.");
        var done = new TaskCompletionSource<string>();
        using (var speech = new SpeechRecognitionEngine(engine))
        {
            speech.LoadGrammar(new DictationGrammar());
            if (wave == null) speech.SetInputToDefaultAudioDevice();
            else speech.SetInputToWaveFile(wave);

            speech.RecognizeCompleted += delegate(object sender, RecognizeCompletedEventArgs result)
            {
                done.TrySetResult(!result.Cancelled && result.Error == null && result.Result != null ? result.Result.Text : null);
            };
            speech.RecognizeAsync(RecognizeMode.Single);
            if (!done.Task.Wait(TimeSpan.FromSeconds(TimeoutSeconds)))
            {
                speech.RecognizeAsyncCancel();
                throw new InvalidOperationException("Listening timed out; nothing was copied or sent.");
            }
            string text = done.Task.Result;
            if (String.IsNullOrWhiteSpace(text))
                throw new InvalidOperationException("No speech recognized; nothing was copied or sent.");
            return text.Trim();
        }
    }

    [STAThread]
    public static int Main(string[] args)
    {
        bool output = args.Length == 3 && args[2] == "--transcript-only";
        bool wave = (args.Length == 2 || output) && args[0] == "--wave";
        if (args.Length != 0 && !wave)
        {
            Console.Error.WriteLine("Usage: argentum-voice [--wave LOCAL.wav [--transcript-only]]");
            return 2;
        }
        try
        {
            string path = wave ? LocalWave(args[1]) : null;
            if (!wave && MessageBox.Show("Listen to the default microphone for one phrase (up to 12 seconds)? Audio is recognized locally and is not saved or sent.",
                Name, MessageBoxButtons.OKCancel, MessageBoxIcon.Question, MessageBoxDefaultButton.Button2) != DialogResult.OK)
                return 0;
            // System.Speech captures the current synchronization context. A
            // message box may install a WinForms context; wait on a worker so
            // recognition completion does not require the UI thread to pump.
            string draft = System.Threading.Tasks.Task.Run(() => Recognize(path)).GetAwaiter().GetResult();
            if (output) { Console.WriteLine(draft); return 0; }
            if (MessageBox.Show("Copy this draft to the system clipboard? Paste into Argentum, edit, then send yourself.\n\n" + draft,
                Name, MessageBoxButtons.YesNo, MessageBoxIcon.Question, MessageBoxDefaultButton.Button2) == DialogResult.Yes)
                Clipboard.SetText(draft);
            return 0;
        }
        catch (Exception e)
        {
            // Do not echo raw recognizer, filesystem or device exceptions,
            // which can contain paths. Expected validation messages are safe.
            string reason = (e is InvalidDataException || e is InvalidOperationException)
                ? e.Message : "Could not read the audio or access the speech recognizer or clipboard.";
            Console.Error.WriteLine(reason);
            if (!output) MessageBox.Show(reason, Name, MessageBoxButtons.OK, MessageBoxIcon.Warning);
            return 1;
        }
    }
}
