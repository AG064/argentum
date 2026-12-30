// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum.bridge;

import android.Manifest;
import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.speech.RecognitionListener;
import android.speech.RecognizerIntent;
import android.speech.SpeechRecognizer;
import android.speech.tts.TextToSpeech;
import android.speech.tts.UtteranceProgressListener;
import android.speech.tts.Voice;

import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import java.util.TreeSet;

/**
 * Voice input and reading aloud with what the phone already has. Only a recognizer
 * and voices that work on the phone itself are used, so no audio or text is sent.
 * Every request returns at once. The Rust side asks again until it is done.
 */
public final class ArgentumVoice {
    private static final int REQUEST_MICROPHONE = 4112;
    private static final String WAIT = "wait";

    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static final Object LOCK = new Object();

    /** The recording at work, so a late answer to an earlier one is dropped. */
    private static int recording;
    private static String heard = WAIT;
    private static SpeechRecognizer recognizer;

    private static TextToSpeech speech;
    private static Boolean speechReady;
    private static String waitingToSpeak;
    private static int reading;
    private static String spoken = "done";

    private ArgentumVoice() {}

    /** The activity is there only while the app is on screen. */
    public static String call(Context app, Activity activity, String what, String text) {
        try {
            switch (what) {
                case "listen":
                    return activity == null ? "error:failed" : listen(activity);
                case "heard":
                    synchronized (LOCK) {
                        return heard;
                    }
                case "finish":
                    MAIN.post(() -> {
                        if (recognizer != null) {
                            recognizer.stopListening();
                        }
                    });
                    return "ok";
                case "cancel":
                    synchronized (LOCK) {
                        recording += 1;
                    }
                    MAIN.post(ArgentumVoice::closeRecognizer);
                    return "ok";
                case "voices":
                    return voices(app);
                case "speak":
                    return speak(app, text);
                case "spoken":
                    synchronized (LOCK) {
                        return spoken;
                    }
                case "quiet":
                    synchronized (LOCK) {
                        reading += 1;
                        waitingToSpeak = null;
                        if (speech != null) {
                            speech.stop();
                        }
                    }
                    return "ok";
                default:
                    return "error:failed";
            }
        } catch (RuntimeException exception) {
            return "error:failed";
        }
    }

    private static String listen(Activity activity) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S
                || !SpeechRecognizer.isOnDeviceRecognitionAvailable(activity)) {
            return "error:recognizer";
        }
        if (activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO)
                != PackageManager.PERMISSION_GRANTED) {
            MAIN.post(() -> activity.requestPermissions(
                    new String[] {Manifest.permission.RECORD_AUDIO}, REQUEST_MICROPHONE));
            return "error:allow";
        }
        int id;
        synchronized (LOCK) {
            recording += 1;
            id = recording;
            heard = WAIT;
        }
        Context context = activity.getApplicationContext();
        MAIN.post(() -> record(context, id));
        return "ok";
    }

    private static void record(Context context, int id) {
        closeRecognizer();
        synchronized (LOCK) {
            if (id != recording) {
                return;
            }
        }
        try {
            recognizer = SpeechRecognizer.createOnDeviceSpeechRecognizer(context);
            recognizer.setRecognitionListener(new Listener(id));
            recognizer.startListening(new Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                    .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL,
                            RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                    .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
                    .putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1));
        } catch (RuntimeException exception) {
            finish(id, "error:recognizer");
        }
    }

    private static void closeRecognizer() {
        if (recognizer != null) {
            recognizer.destroy();
            recognizer = null;
        }
    }

    private static void finish(int id, String answer) {
        synchronized (LOCK) {
            if (id != recording || !heard.equals(WAIT)) {
                return;
            }
            heard = answer;
        }
        // Not from inside a callback of the recognizer itself.
        MAIN.post(() -> {
            synchronized (LOCK) {
                if (id != recording) {
                    return;
                }
            }
            closeRecognizer();
        });
    }

    private static final class Listener implements RecognitionListener {
        private final int id;

        Listener(int id) {
            this.id = id;
        }

        @Override
        public void onResults(Bundle results) {
            ArrayList<String> words =
                    results.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);
            finish(id, "words:" + (words == null || words.isEmpty() ? "" : words.get(0)));
        }

        @Override
        public void onError(int error) {
            switch (error) {
                case SpeechRecognizer.ERROR_NO_MATCH:
                case SpeechRecognizer.ERROR_SPEECH_TIMEOUT:
                    finish(id, "error:nothing");
                    break;
                case SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS:
                case SpeechRecognizer.ERROR_AUDIO:
                    finish(id, "error:microphone");
                    break;
                case SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED:
                case SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE:
                    finish(id, "error:language");
                    break;
                default:
                    finish(id, "error:failed");
            }
        }

        @Override
        public void onReadyForSpeech(Bundle params) {}

        @Override
        public void onBeginningOfSpeech() {}

        @Override
        public void onRmsChanged(float rms) {}

        @Override
        public void onBufferReceived(byte[] buffer) {}

        @Override
        public void onEndOfSpeech() {}

        @Override
        public void onPartialResults(Bundle results) {}

        @Override
        public void onEvent(int type, Bundle params) {}
    }

    /** Starts the speech service of the phone when it is first needed. */
    private static void prepare(Context context) {
        synchronized (LOCK) {
            if (speech != null && speechReady != Boolean.FALSE) {
                return;
            }
            speechReady = null;
            speech = new TextToSpeech(context.getApplicationContext(), status -> {
                synchronized (LOCK) {
                    speechReady = status == TextToSpeech.SUCCESS;
                    LOCK.notifyAll();
                    if (waitingToSpeak != null) {
                        String text = waitingToSpeak;
                        waitingToSpeak = null;
                        say(text);
                    }
                }
            });
        }
    }

    private static List<Voice> offlineVoices() {
        List<Voice> offline = new ArrayList<>();
        Set<Voice> all = speech.getVoices();
        if (all != null) {
            for (Voice voice : all) {
                if (!voice.isNetworkConnectionRequired()
                        && !voice.getFeatures().contains(
                                TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED)) {
                    offline.add(voice);
                }
            }
        }
        return offline;
    }

    private static String voices(Context context) {
        prepare(context);
        synchronized (LOCK) {
            long until = System.currentTimeMillis() + 3_000;
            while (speechReady == null && System.currentTimeMillis() < until) {
                try {
                    LOCK.wait(100);
                } catch (InterruptedException exception) {
                    Thread.currentThread().interrupt();
                    return "error:failed";
                }
            }
            if (speechReady != Boolean.TRUE) {
                return "error:voice";
            }
            Set<String> names = new TreeSet<>();
            for (Voice voice : offlineVoices()) {
                names.add(voice.getName());
            }
            return String.join("\n", names);
        }
    }

    private static String speak(Context context, String request) {
        prepare(context);
        synchronized (LOCK) {
            reading += 1;
            spoken = WAIT;
            if (speechReady == null) {
                waitingToSpeak = request;
            } else {
                say(request);
            }
        }
        return "ok";
    }

    /** Reads speed, pitch, voice and text. The caller holds the lock. */
    private static void say(String request) {
        String[] parts = request.split("\n", 4);
        if (speechReady != Boolean.TRUE || parts.length < 4) {
            spoken = "error:voice";
            return;
        }
        speech.setSpeechRate((float) Math.pow(2, Integer.parseInt(parts[0]) / 10.0));
        speech.setPitch((float) Math.pow(2, Integer.parseInt(parts[1]) / 20.0));
        Voice wanted = choose(parts[2]);
        if (wanted == null || speech.setVoice(wanted) != TextToSpeech.SUCCESS) {
            spoken = "error:voice";
            return;
        }
        int id = reading;
        speech.setOnUtteranceProgressListener(new UtteranceProgressListener() {
            @Override
            public void onStart(String part) {}

            @Override
            public void onDone(String part) {
                if (part.equals(id + ":last")) {
                    end(id, "done");
                }
            }

            @Override
            public void onError(String part) {
                end(id, "error:failed");
            }

            @Override
            public void onError(String part, int code) {
                end(id, "error:failed");
            }
        });
        speech.stop();
        List<String> pieces = pieces(parts[3], TextToSpeech.getMaxSpeechInputLength() - 1);
        for (int index = 0; index < pieces.size(); index++) {
            boolean last = index == pieces.size() - 1;
            if (speech.speak(pieces.get(index), TextToSpeech.QUEUE_ADD, null,
                    id + ":" + (last ? "last" : index)) != TextToSpeech.SUCCESS) {
                spoken = "error:failed";
                return;
            }
        }
    }

    private static void end(int id, String how) {
        synchronized (LOCK) {
            if (id == reading) {
                spoken = how;
            }
        }
    }

    /** The named voice, or the one the phone is set to, or any that works offline. */
    private static Voice choose(String name) {
        List<Voice> offline = offlineVoices();
        Voice set = speech.getDefaultVoice();
        Voice language = null;
        for (Voice voice : offline) {
            if (voice.getName().equals(name)) {
                return voice;
            }
            if (language == null && set != null
                    && voice.getLocale().equals(set.getLocale())) {
                language = voice;
            }
        }
        if (set != null && offline.contains(set)) {
            return set;
        }
        return language != null || offline.isEmpty() ? language : offline.get(0);
    }

    /** Cuts long text at spaces, because one request to the service is limited. */
    private static List<String> pieces(String text, int most) {
        List<String> pieces = new ArrayList<>();
        String rest = text;
        while (rest.length() > most) {
            int cut = rest.lastIndexOf(' ', most);
            cut = cut <= 0 ? most : cut;
            pieces.add(rest.substring(0, cut));
            rest = rest.substring(cut);
        }
        pieces.add(rest);
        return pieces;
    }
}
