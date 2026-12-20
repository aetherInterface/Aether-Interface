using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Media;
using System.Speech.Recognition;
using System.Speech.Synthesis;
using System.Text;
using System.Threading;

namespace AetherSiri
{
    internal static class Program
    {
        private static SpeechRecognitionEngine _engine;
        private static SpeechSynthesizer _synth;
        private static Grammar _wakeGrammar;
        private static Grammar _cmdGrammar;
        private static Grammar _freeGrammar;
        private static readonly object _lock = new object();

        private static volatile bool _running = true;
        private static volatile bool _listeningCommand = false;
        private static volatile bool _isSpeaking = false;
        private static volatile bool _voiceReplyEnabled = true;
        private static volatile bool _wakeWordEnabled = true;
        private static DateTime _listenDeadline = DateTime.MinValue;
        private static DateTime _suppressUntil = DateTime.MinValue;
        private static string _cultureTag = "es-ES";
        private static CultureInfo _cultureInfo;
        private static byte[] _wakeChimeWav;
        private static byte[] _doneChimeWav;
        private static string[] _extraAppNames = new string[0];

        [STAThread]
        private static int Main(string[] args)
        {
            Console.OutputEncoding = Encoding.UTF8;
            Console.InputEncoding = Encoding.UTF8;

            _wakeChimeWav = BuildChimeWav(587.33, 880.0, 0.13);   // D5 -> A5 Apple-style chime
            _doneChimeWav = BuildChimeWav(880.0, 659.25, 0.11);   // A5 -> E5 close tone

            if (!InitSpeech(args))
            {
                Emit("ERROR", "NO_RECOGNIZER");
                return 1;
            }

            Thread watcher = new Thread(WatchLoop);
            watcher.IsBackground = true;
            watcher.Start();

            Emit("READY", _cultureTag);

            try
            {
                string line;
                while (_running && (line = Console.ReadLine()) != null)
                {
                    HandleParentCommand(line.Trim());
                }
            }
            catch { }

            _running = false;
            ShutdownSpeech();
            return 0;
        }

        private static bool InitSpeech(string[] args)
        {
            try
            {
                string preferred = (args != null && args.Length > 0 && !string.IsNullOrEmpty(args[0]))
                    ? args[0]
                    : "es-ES";

                RecognizerInfo chosen = null;
                var all = SpeechRecognitionEngine.InstalledRecognizers();
                if (all == null || all.Count == 0)
                    return false;

                foreach (var r in all)
                {
                    if (r.Culture.Name.Equals(preferred, StringComparison.OrdinalIgnoreCase))
                    {
                        chosen = r;
                        break;
                    }
                }
                if (chosen == null && preferred.Length >= 2)
                {
                    string prefix = preferred.Substring(0, 2);
                    foreach (var r in all)
                    {
                        if (r.Culture.TwoLetterISOLanguageName.Equals(prefix, StringComparison.OrdinalIgnoreCase))
                        {
                            chosen = r;
                            break;
                        }
                    }
                }
                if (chosen == null)
                    chosen = all[0];

                _cultureTag = chosen.Culture.Name;
                _cultureInfo = chosen.Culture;
                _engine = new SpeechRecognitionEngine(chosen.Id);
                _engine.SetInputToDefaultAudioDevice();
                try { _engine.UpdateRecognizerSetting("CFGConfidenceRejectionThreshold", 12); } catch { }
                _engine.BabbleTimeout = TimeSpan.FromSeconds(1.5);
                _engine.InitialSilenceTimeout = TimeSpan.FromSeconds(0);
                _engine.EndSilenceTimeout = TimeSpan.FromSeconds(0.55);
                _engine.EndSilenceTimeoutAmbiguous = TimeSpan.FromSeconds(0.85);

                _wakeGrammar = BuildWakeGrammar(_cultureInfo);
                _cmdGrammar = BuildLocalCommandGrammar(_cultureInfo, _extraAppNames);
                _freeGrammar = BuildFreeDictationCommandGrammar(_cultureInfo);

                _wakeGrammar.Enabled = true;
                _cmdGrammar.Enabled = false;
                _freeGrammar.Enabled = false;

                _engine.LoadGrammar(_wakeGrammar);
                _engine.LoadGrammar(_cmdGrammar);
                _engine.LoadGrammar(_freeGrammar);

                _engine.SpeechRecognized += OnSpeechRecognized;
                _engine.SpeechRecognitionRejected += OnSpeechRejected;
                _engine.SpeechHypothesized += OnSpeechHypothesized;
                _engine.AudioLevelUpdated += OnAudioLevelUpdated;
                _engine.RecognizerUpdateReached += OnRecognizerUpdateReached;
                _engine.RecognizeCompleted += OnRecognizeCompleted;

                _engine.RecognizeAsync(RecognizeMode.Multiple);

                _synth = new SpeechSynthesizer();
                _synth.SetOutputToDefaultAudioDevice();
                _synth.Rate = 1;
                _synth.Volume = 92;
                SelectVoiceForCulture(_cultureTag);
                _synth.SpeakCompleted += delegate
                {
                    _isSpeaking = false;
                    _suppressUntil = DateTime.UtcNow.AddMilliseconds(350);
                    Emit("SPEAK_DONE", "");
                };
                return true;
            }
            catch (Exception ex)
            {
                Emit("ERROR", ex.Message.Replace("\r", " ").Replace("\n", " "));
                return false;
            }
        }

        private static void SelectVoiceForCulture(string cultureName)
        {
            if (_synth == null) return;
            try
            {
                string prefix = cultureName.Length >= 2 ? cultureName.Substring(0, 2) : "es";
                foreach (var v in _synth.GetInstalledVoices())
                {
                    if (!v.Enabled) continue;
                    if (v.VoiceInfo.Culture.Name.Equals(cultureName, StringComparison.OrdinalIgnoreCase))
                    {
                        _synth.SelectVoice(v.VoiceInfo.Name);
                        return;
                    }
                }
                foreach (var v in _synth.GetInstalledVoices())
                {
                    if (!v.Enabled) continue;
                    if (v.VoiceInfo.Culture.TwoLetterISOLanguageName.Equals(prefix, StringComparison.OrdinalIgnoreCase))
                    {
                        _synth.SelectVoice(v.VoiceInfo.Name);
                        return;
                    }
                }
            }
            catch { }
        }

        private static Grammar BuildWakeGrammar(CultureInfo ci)
        {
            bool isEs = ci.TwoLetterISOLanguageName.Equals("es", StringComparison.OrdinalIgnoreCase);
            // Include real Spanish SAPI phonetic variants ("oye sidi", "oye ciri", "oye serie")!
            Choices wakes = isEs
                ? new Choices(
                    "oye siri", "oye sidi", "oye ciri", "oye serie", "oye siria",
                    "hey siri", "hola siri", "hola sidi", "oye aether", "oye eter", "hey aether"
                )
                : new Choices("hey siri", "hi siri", "hey aether", "oye siri");

            Choices root = new Choices();
            root.Add(wakes);

            Choices quick = isEs
                ? new Choices(
                    "pausa", "reproduce", "siguiente canción", "canción anterior", "qué canción es",
                    "sube el volumen", "baja el volumen", "silencia", "quita el silencio",
                    "silencia el micro", "activa el micro",
                    "sube el volumen de spotify", "baja el volumen de spotify", "silencia spotify",
                    "sube el volumen de discord", "baja el volumen de discord", "silencia discord",
                    "abre spotify", "abre discord", "abre brave", "abre chrome", "abre steam", "abre rocket league",
                    "qué hora es", "qué tiempo hace", "bloquea el pc", "bloquea el ordenador", "cambia el fondo", "haz una captura"
                )
                : new Choices(
                    "pause", "play", "next song", "previous song", "volume up", "volume down",
                    "mute", "unmute", "open spotify", "open discord", "what time is it", "what is the weather", "lock my pc"
                );
            GrammarBuilder oneShot = new GrammarBuilder();
            oneShot.Culture = ci;
            oneShot.Append(wakes);
            oneShot.Append(quick);
            root.Add(oneShot);

            GrammarBuilder gb = new GrammarBuilder(root);
            gb.Culture = ci;
            Grammar g = new Grammar(gb);
            g.Name = "wake";
            g.Priority = 127;
            g.Weight = 1.0f;
            return g;
        }

        private static Grammar BuildLocalCommandGrammar(CultureInfo ci, string[] extraApps)
        {
            bool isEs = ci.TwoLetterISOLanguageName.Equals("es", StringComparison.OrdinalIgnoreCase);
            var appList = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
            {
                "spotify", "discord", "brave", "chrome", "google chrome", "edge", "firefox",
                "steam", "epic games", "rocket league", "valorant", "whatsapp", "telegram",
                "youtube", "twitch", "netflix", "chatgpt", "obs", "calculadora", "bloc de notas",
                "explorador", "explorador de archivos", "archivos", "ajustes", "configuración",
                "terminal", "consola", "paint", "administrador de tareas", "tareas", "spotlight",
                "papelera", "descargas", "documentos", "escritorio", "vscode", "visual studio",
                "notepad", "calculator", "explorer", "settings", "task manager", "music", "música",
                "roblox", "minecraft", "fortnite", "league of legends", "antigravity"
            };
            if (extraApps != null)
            {
                foreach (string a in extraApps)
                {
                    string clean = (a ?? "").Trim().ToLowerInvariant();
                    if (clean.Length >= 2 && clean.Length <= 32)
                        appList.Add(clean);
                }
            }
            string[] appArr = new string[appList.Count];
            appList.CopyTo(appArr);
            var apps = new Choices(appArr);

            var pcts = new Choices(
                "0", "5", "10", "15", "20", "25", "30", "35", "40", "45", "50",
                "55", "60", "65", "70", "75", "80", "85", "90", "95", "100",
                "cero", "diez", "quince", "veinte", "veinticinco", "treinta", "cuarenta", "cincuenta",
                "sesenta", "setenta", "ochenta", "noventa", "cien", "máximo", "mínimo", "mitad"
            );
            var nums = new Choices(
                "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "12", "15", "20", "25", "30", "40", "45", "50", "60",
                "un", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve", "diez",
                "quince", "veinte", "veinticinco", "treinta", "cuarenta y cinco", "sesenta"
            );

            Choices all = new Choices();
            if (isEs)
            {
                all.Add(new Choices(
                    "pausa", "pausa la música", "para la música", "detén la música",
                    "reproduce", "pon música", "pon la música", "sigue la música", "reanuda la música",
                    "siguiente", "siguiente canción", "pasa de canción", "cambia de canción", "otra canción", "salta esta canción",
                    "canción anterior", "anterior", "pon la anterior", "vuelve atrás", "repite la canción",
                    "qué está sonando", "qué canción es", "qué canción está sonando", "quién canta esto",
                    "cambia de reproductor",
                    "sube el volumen", "baja el volumen", "sube un poco el volumen", "baja un poco el volumen",
                    "sube el volumen al máximo", "pon el volumen al máximo", "baja el volumen al mínimo",
                    "silencia", "silencia el volumen", "silencia el pc", "pon silencio", "quita el silencio", "activa el sonido",
                    "silencia el micrófono", "silencia el micro", "mutea el micro", "activa el micrófono", "activa el micro", "desmutea el micro",
                    "sube el micrófono", "baja el micrófono", "sube el micro", "baja el micro",
                    "cambia a auriculares", "cambia a altavoces", "cambia a cascos", "pon los auriculares", "pon los altavoces", "pon los cascos",
                    "qué hora es", "dime la hora", "qué día es hoy", "en qué fecha estamos", "qué fecha es hoy",
                    "qué tiempo hace", "qué temperatura hace", "va a llover", "dime el clima", "cómo está el clima",
                    "cómo está la bolsa", "dime la bolsa", "cómo van las acciones",
                    "qué recordatorios tengo", "lee mis recordatorios", "limpia los recordatorios",
                    "pon un pomodoro", "inicia un pomodoro", "pausa el temporizador", "reanuda el temporizador",
                    "cancela el temporizador", "para el temporizador", "cuánto queda del temporizador",
                    "bloquea el pc", "bloquea la pantalla", "bloquear pantalla", "bloquea el ordenador",
                    "cambia el fondo", "cambia el fondo de pantalla", "siguiente fondo", "otro fondo",
                    "pon fondo cobalto", "pon fondo zafiro", "pon fondo amatista", "pon fondo titanio",
                    "pon fondo aurora", "pon fondo esmeralda", "pon fondo sakura", "pon fondo rubí", "pon fondo ártico",
                    "oculta los widgets", "muestra los widgets", "esconde los widgets", "enseña los widgets",
                    "oculta el dock", "muestra el dock", "oculta la barra de tareas", "muestra la barra de tareas",
                    "modo zen", "oculta los iconos", "muestra los iconos",
                    "activa el modo café", "desactiva el modo café", "no apagues la pantalla",
                    "haz una captura", "haz una captura de pantalla", "captura de pantalla",
                    "abre spotlight", "abre ajustes", "abre el cuentagotas", "abre el portapapeles", "historial del portapapeles",
                    "ventana a la izquierda", "ventana a la derecha", "maximiza la ventana", "minimiza todo", "muestra el escritorio",
                    "cómo está el pc", "rendimiento del pc", "cuánta ram uso", "cuánta cpu uso", "qué batería tengo", "velocidad de internet",
                    "vacía la papelera", "suspende el pc",
                    "tira una moneda", "cara o cruz", "tira un dado", "lanza un dado", "dime un número aleatorio",
                    "cuenta un chiste", "cuéntame un chiste", "dime un chiste",
                    "hola siri", "hola", "gracias", "gracias siri", "qué puedes hacer", "ayuda", "cancelar", "nada", "cierra siri"
                ));

                GrammarBuilder openApp = new GrammarBuilder();
                openApp.Culture = ci;
                openApp.Append(new Choices("abre", "abrir", "inicia", "lanza", "pon"));
                openApp.Append(apps);
                all.Add(openApp);

                GrammarBuilder closeApp = new GrammarBuilder();
                closeApp.Culture = ci;
                closeApp.Append(new Choices("cierra", "cerrar"));
                closeApp.Append(apps);
                all.Add(closeApp);

                GrammarBuilder appVolDir = new GrammarBuilder();
                appVolDir.Culture = ci;
                appVolDir.Append(new Choices("sube", "baja", "sube mucho", "baja mucho"));
                appVolDir.Append(new Choices("el volumen de", "el volumen a", "el sonido de"));
                appVolDir.Append(apps);
                all.Add(appVolDir);

                GrammarBuilder appVolSet = new GrammarBuilder();
                appVolSet.Culture = ci;
                appVolSet.Append(new Choices("pon el volumen de", "pon", "ajusta el volumen de", "baja el volumen de", "sube el volumen de"));
                appVolSet.Append(apps);
                appVolSet.Append(new Choices("al", "a"));
                appVolSet.Append(pcts);
                GrammarBuilder pctOpt = new GrammarBuilder("por ciento");
                pctOpt.Culture = ci;
                appVolSet.Append(pctOpt, 0, 1);
                all.Add(appVolSet);

                GrammarBuilder appMute = new GrammarBuilder();
                appMute.Culture = ci;
                appMute.Append(new Choices("silencia", "mutea", "quita el silencio a", "desmutea", "activa el sonido de"));
                appMute.Append(apps);
                all.Add(appMute);

                GrammarBuilder masterVol = new GrammarBuilder();
                masterVol.Culture = ci;
                masterVol.Append(new Choices("pon el volumen al", "volumen al", "pon el sonido al", "pon el micro al", "pon el micrófono al"));
                masterVol.Append(pcts);
                GrammarBuilder pctOpt2 = new GrammarBuilder("por ciento");
                pctOpt2.Culture = ci;
                masterVol.Append(pctOpt2, 0, 1);
                all.Add(masterVol);

                GrammarBuilder timerCmd = new GrammarBuilder();
                timerCmd.Culture = ci;
                timerCmd.Append(new Choices("pon un temporizador de", "temporizador de", "pon una cuenta atrás de", "avísame en", "pon alarma en"));
                timerCmd.Append(nums);
                timerCmd.Append(new Choices("minutos", "minuto", "segundos", "segundo", "hora", "horas"));
                all.Add(timerCmd);

                GrammarBuilder mathCmd = new GrammarBuilder();
                mathCmd.Culture = ci;
                mathCmd.Append(new Choices("cuánto es", "calcula"));
                mathCmd.Append(nums);
                mathCmd.Append(new Choices("más", "menos", "por", "entre"));
                mathCmd.Append(nums);
                all.Add(mathCmd);
            }
            else
            {
                all.Add(new Choices(
                    "pause", "pause music", "play", "play music", "resume music",
                    "next song", "next track", "skip song", "previous song", "what is playing",
                    "volume up", "volume down", "mute", "unmute", "mute microphone", "unmute microphone",
                    "what time is it", "what day is it", "what is the weather",
                    "lock my pc", "lock screen", "change wallpaper", "next wallpaper",
                    "hide widgets", "show widgets", "hide taskbar", "show taskbar",
                    "take a screenshot", "open spotlight", "open settings",
                    "flip a coin", "roll a dice", "tell me a joke", "cancel"
                ));
                GrammarBuilder openApp = new GrammarBuilder();
                openApp.Culture = ci;
                openApp.Append(new Choices("open", "launch", "start", "close"));
                openApp.Append(apps);
                all.Add(openApp);

                GrammarBuilder appVol = new GrammarBuilder();
                appVol.Culture = ci;
                appVol.Append(new Choices("turn up", "turn down", "mute", "unmute"));
                appVol.Append(apps);
                all.Add(appVol);
            }

            GrammarBuilder root = new GrammarBuilder(all);
            root.Culture = ci;
            Grammar g = new Grammar(root);
            g.Name = "commands";
            g.Priority = 126;
            g.Weight = 1.0f;
            return g;
        }

        /// Dedicated lower-weight wildcard grammar ONLY for open-ended phrases ("cambia la canción a ...", "recuérdame ...", "busca ...").
        /// Kept separate from _cmdGrammar so structured commands NEVER lose confidence!
        private static Grammar BuildFreeDictationCommandGrammar(CultureInfo ci)
        {
            bool isEs = ci.TwoLetterISOLanguageName.Equals("es", StringComparison.OrdinalIgnoreCase);
            GrammarBuilder gb = new GrammarBuilder();
            gb.Culture = ci;
            gb.Append(isEs
                ? new Choices(
                    "cambia la canción a", "cambia la canción por", "pon la canción",
                    "pon la canción de", "reproduce la canción", "busca la canción",
                    "pon en spotify", "busca en spotify", "pon en youtube", "busca en youtube",
                    "busca en google", "busca", "recuérdame", "añade un recordatorio", "anota", "escribe una nota"
                )
                : new Choices("change the song to", "play song", "search google for", "search youtube for", "remind me to", "note"));
            gb.AppendDictation();
            Grammar g = new Grammar(gb);
            g.Name = "free";
            g.Priority = 40;
            g.Weight = 0.25f;
            return g;
        }

        private static void OnRecognizerUpdateReached(object sender, RecognizerUpdateReachedEventArgs e)
        {
            string op = e.UserToken as string;
            if (string.IsNullOrEmpty(op) || _engine == null) return;
            try
            {
                if (op == "MODE_LISTEN")
                {
                    _wakeGrammar.Enabled = false;
                    _cmdGrammar.Enabled = true;
                    _freeGrammar.Enabled = true;
                }
                else if (op == "MODE_SLEEP")
                {
                    _cmdGrammar.Enabled = false;
                    _freeGrammar.Enabled = false;
                    _wakeGrammar.Enabled = _wakeWordEnabled;
                }
                else if (op == "REBUILD_APPS")
                {
                    bool wasCmdOn = _cmdGrammar.Enabled;
                    _engine.UnloadGrammar(_cmdGrammar);
                    _cmdGrammar = BuildLocalCommandGrammar(_cultureInfo, _extraAppNames);
                    _cmdGrammar.Enabled = wasCmdOn;
                    _engine.LoadGrammar(_cmdGrammar);
                }
            }
            catch { }
        }

        private static void EnterListeningMode(bool playChime)
        {
            lock (_lock)
            {
                if (_engine == null) return;
                _listeningCommand = true;
                _listenDeadline = DateTime.UtcNow.AddSeconds(8.5);
                try { _engine.RequestRecognizerUpdate("MODE_LISTEN"); } catch { }
            }
            if (playChime)
                PlayWavAsync(_wakeChimeWav);
            Emit("WAKE", "");
        }

        private static void ExitListeningMode(bool playDone)
        {
            bool wasListening;
            lock (_lock)
            {
                wasListening = _listeningCommand;
                _listeningCommand = false;
                if (_engine != null)
                {
                    try { _engine.RequestRecognizerUpdate("MODE_SLEEP"); } catch { }
                }
            }
            if (wasListening && playDone)
                PlayWavAsync(_doneChimeWav);
        }

        private static void OnSpeechHypothesized(object sender, SpeechHypothesizedEventArgs e)
        {
            if (!_listeningCommand || _isSpeaking || e == null || e.Result == null) return;
            string txt = (e.Result.Text ?? "").Trim();
            if (txt.Length >= 2)
            {
                _listenDeadline = DateTime.UtcNow.AddSeconds(4.5);
                Emit("PARTIAL", txt);
            }
        }

        private static void OnSpeechRejected(object sender, SpeechRecognitionRejectedEventArgs e)
        {
            if (_isSpeaking || DateTime.UtcNow < _suppressUntil || e == null || e.Result == null) return;
            // SAPI Spanish often puts "oye siri" / "oye sidi" in Alternates with conf ~0.34-0.48!
            foreach (var alt in e.Result.Alternates)
            {
                string txt = (alt.Text ?? "").Trim();
                if (!_listeningCommand && _wakeWordEnabled && alt.Confidence >= 0.34f && LooksLikeWake(txt))
                {
                    HandleWakeText(txt);
                    return;
                }
                if (_listeningCommand && alt.Confidence >= 0.30f && txt.Length >= 3)
                {
                    string clean = StripWakePrefix(txt);
                    if (clean.Length >= 2)
                    {
                        ExitListeningMode(false);
                        Emit("CMD", clean);
                        return;
                    }
                }
            }
        }

        private static void OnSpeechRecognized(object sender, SpeechRecognizedEventArgs e)
        {
            if (_isSpeaking || DateTime.UtcNow < _suppressUntil || e == null || e.Result == null) return;
            string txt = (e.Result.Text ?? "").Trim();
            float conf = e.Result.Confidence;
            string gName = (e.Result.Grammar != null) ? e.Result.Grammar.Name : "";

            if (!_listeningCommand)
            {
                if (_wakeWordEnabled && gName == "wake" && conf >= 0.36f)
                {
                    HandleWakeText(txt);
                }
                return;
            }

            // Active command mode: calibrated for Spanish SAPI 8.0 confidence distribution (0.50-0.75 typical!)
            float minConf = (gName == "commands") ? 0.30f : 0.16f;
            if (conf >= minConf && txt.Length >= 2)
            {
                string clean = StripWakePrefix(txt);
                if (clean.Length >= 2)
                {
                    ExitListeningMode(false);
                    Emit("CMD", clean);
                }
            }
        }

        private static bool LooksLikeWake(string txt)
        {
            string l = (txt ?? "").ToLowerInvariant();
            return l.Contains("siri") || l.Contains("sidi") || l.Contains("ciri") || l.Contains("serie") || l.Contains("aether") || l.Contains("eter");
        }

        private static void HandleWakeText(string txt)
        {
            string afterWake = StripWakePrefix(txt);
            if (afterWake.Length >= 3 && !afterWake.Equals(txt, StringComparison.OrdinalIgnoreCase))
            {
                PlayWavAsync(_wakeChimeWav);
                Emit("CMD", afterWake);
            }
            else
            {
                EnterListeningMode(true);
            }
        }

        private static string StripWakePrefix(string s)
        {
            string lower = s.ToLowerInvariant().Trim();
            string[] prefixes =
            {
                "oye siri ", "oye sidi ", "oye ciri ", "oye serie ", "oye siria ",
                "hey siri ", "hola siri ", "hola sidi ", "oye aether ", "oye eter ", "hey aether ", "siri "
            };
            foreach (string p in prefixes)
            {
                if (lower.StartsWith(p))
                    return s.Substring(p.Length).Trim();
            }
            return s.Trim();
        }

        private static DateTime _lastLvlEmit = DateTime.MinValue;
        private static void OnAudioLevelUpdated(object sender, AudioLevelUpdatedEventArgs e)
        {
            if (!_listeningCommand || _isSpeaking) return;
            DateTime now = DateTime.UtcNow;
            if ((now - _lastLvlEmit).TotalMilliseconds >= 35)
            {
                _lastLvlEmit = now;
                Emit("LVL", e.AudioLevel.ToString(CultureInfo.InvariantCulture));
            }
        }

        private static void OnRecognizeCompleted(object sender, RecognizeCompletedEventArgs e)
        {
            if (_running && _engine != null && !e.Cancelled)
            {
                try { _engine.RecognizeAsync(RecognizeMode.Multiple); } catch { }
            }
        }

        private static void WatchLoop()
        {
            while (_running)
            {
                Thread.Sleep(150);
                if (_listeningCommand && DateTime.UtcNow >= _listenDeadline)
                {
                    ExitListeningMode(true);
                    Emit("TIMEOUT", "");
                }
            }
        }

        private static void HandleParentCommand(string line)
        {
            if (string.IsNullOrEmpty(line)) return;
            if (line == "QUIT")
            {
                _running = false;
                return;
            }
            if (line == "LISTEN")
            {
                if (_synth != null) { try { _synth.SpeakAsyncCancelAll(); } catch { } }
                _isSpeaking = false;
                _suppressUntil = DateTime.MinValue;
                EnterListeningMode(true);
                return;
            }
            if (line == "CANCEL")
            {
                ExitListeningMode(false);
                if (_synth != null) { try { _synth.SpeakAsyncCancelAll(); } catch { } }
                _isSpeaking = false;
                Emit("IDLE", "");
                return;
            }
            if (line.StartsWith("WAKE:"))
            {
                _wakeWordEnabled = (line.Substring(5) == "1");
                if (!_listeningCommand && _engine != null)
                {
                    try { _engine.RequestRecognizerUpdate("MODE_SLEEP"); } catch { }
                }
                return;
            }
            if (line.StartsWith("VOICE:"))
            {
                _voiceReplyEnabled = (line.Substring(6) == "1");
                return;
            }
            if (line.StartsWith("APPS:"))
            {
                string list = line.Substring(5);
                if (!string.IsNullOrEmpty(list) && _engine != null)
                {
                    _extraAppNames = list.Split(new[] { '|' }, StringSplitOptions.RemoveEmptyEntries);
                    try { _engine.RequestRecognizerUpdate("REBUILD_APPS"); } catch { }
                }
                return;
            }
            if (line.StartsWith("SPEAK:"))
            {
                if (!_voiceReplyEnabled || _synth == null) return;
                string payload = line.Substring(6).Trim();
                if (payload.Length == 0) return;
                try
                {
                    _synth.SpeakAsyncCancelAll();
                    _isSpeaking = true;
                    _synth.SpeakAsync(payload);
                }
                catch
                {
                    _isSpeaking = false;
                }
            }
        }

        private static void ShutdownSpeech()
        {
            try
            {
                if (_engine != null)
                {
                    _engine.RecognizeAsyncCancel();
                    _engine.Dispose();
                    _engine = null;
                }
                if (_synth != null)
                {
                    _synth.SpeakAsyncCancelAll();
                    _synth.Dispose();
                    _synth = null;
                }
            }
            catch { }
        }

        private static void Emit(string kind, string payload)
        {
            try
            {
                string safe = (payload ?? "").Replace("\r", " ").Replace("\n", " ");
                Console.WriteLine(kind + "|" + safe);
                Console.Out.Flush();
            }
            catch { }
        }

        private static byte[] BuildChimeWav(double freq1, double freq2, double noteSec)
        {
            int sr = 22050;
            int n1 = (int)(sr * noteSec);
            int n2 = (int)(sr * (noteSec * 1.45));
            int total = n1 + n2;
            byte[] pcm = new byte[44 + total * 2];

            Encoding.ASCII.GetBytes("RIFF").CopyTo(pcm, 0);
            BitConverter.GetBytes(36 + total * 2).CopyTo(pcm, 4);
            Encoding.ASCII.GetBytes("WAVEfmt ").CopyTo(pcm, 8);
            BitConverter.GetBytes(16).CopyTo(pcm, 16);
            BitConverter.GetBytes((short)1).CopyTo(pcm, 20);
            BitConverter.GetBytes((short)1).CopyTo(pcm, 22);
            BitConverter.GetBytes(sr).CopyTo(pcm, 24);
            BitConverter.GetBytes(sr * 2).CopyTo(pcm, 28);
            BitConverter.GetBytes((short)2).CopyTo(pcm, 32);
            BitConverter.GetBytes((short)16).CopyTo(pcm, 34);
            Encoding.ASCII.GetBytes("data").CopyTo(pcm, 36);
            BitConverter.GetBytes(total * 2).CopyTo(pcm, 40);

            for (int i = 0; i < total; i++)
            {
                bool second = i >= n1;
                double t = (second ? (i - n1) : i) / (double)sr;
                double f = second ? freq2 : freq1;
                double env = Math.Sin(Math.Min(1.0, t / 0.012) * Math.PI * 0.5) * Math.Exp(-t * (second ? 9.5 : 11.0));
                double s = (Math.Sin(2.0 * Math.PI * f * t) + 0.28 * Math.Sin(4.0 * Math.PI * f * t)) * env * 0.24;
                short v = (short)Math.Max(-32767, Math.Min(32767, (int)(s * 32767.0)));
                int off = 44 + i * 2;
                pcm[off] = (byte)(v & 0xFF);
                pcm[off + 1] = (byte)((v >> 8) & 0xFF);
            }
            return pcm;
        }

        private static void PlayWavAsync(byte[] wav)
        {
            if (wav == null) return;
            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    using (var ms = new MemoryStream(wav, false))
                    using (var sp = new SoundPlayer(ms))
                    {
                        sp.PlaySync();
                    }
                }
                catch { }
            });
        }
    }
}
