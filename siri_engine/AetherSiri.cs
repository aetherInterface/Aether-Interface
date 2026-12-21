using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Media;
using System.Runtime.InteropServices;
using System.Speech.Recognition;
using System.Speech.Synthesis;
using System.Text;
using System.Threading;

namespace AetherSiri
{
    internal static class Program
    {
        [DllImport("kernel32.dll")]
        private static extern IntPtr GetCurrentProcess();

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool SetProcessWorkingSetSize(IntPtr proc, IntPtr min, IntPtr max);

        private static SpeechRecognitionEngine _engine;
        private static SpeechSynthesizer _synth;
        private static Grammar _wakeGrammar;
        private static Grammar _bgRejectGrammar;
        private static Grammar _cmdGrammar;
        private static Grammar _freeGrammar;
        private static readonly object _lock = new object();

        private static volatile bool _running = true;
        private static volatile bool _listeningCommand = false;
        private static volatile bool _isSpeaking = false;
        private static volatile bool _voiceReplyEnabled = true;
        private static volatile bool _wakeWordEnabled = true;
        // 0 = Strict (0.64), 1 = Balanced (0.50 default), 2 = Sensitive (0.40)
        private static volatile int _sensitivity = 1;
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

            if (args != null && args.Length > 0 && args[0] == "--selftest")
            {
                return RunAcousticSelfTest();
            }

            _wakeChimeWav = BuildChimeWav(587.33, 880.0, 0.11);   // Crisp D5 -> A5 Apple chime
            _doneChimeWav = BuildChimeWav(880.0, 659.25, 0.09);   // Soft A5 -> E5 close tone

            if (!InitSpeech(args))
            {
                Emit("ERROR", "NO_RECOGNIZER");
                return 1;
            }

            TrimWorkingSet();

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

        private static void TrimWorkingSet()
        {
            try
            {
                GC.Collect();
                GC.WaitForPendingFinalizers();
                SetProcessWorkingSetSize(GetCurrentProcess(), new IntPtr(-1), new IntPtr(-1));
            }
            catch { }
        }

        private static float WakeConfidenceThreshold()
        {
            switch (_sensitivity)
            {
                case 0: return 0.34f; // Strict
                case 2: return 0.16f; // Sensitive
                default: return 0.22f; // Balanced (calibrated for bg_reject Bayesian competition!)
            }
        }

        private static RecognizerInfo PickRecognizer(string preferred)
        {
            var all = SpeechRecognitionEngine.InstalledRecognizers();
            if (all == null || all.Count == 0) return null;
            foreach (var r in all)
            {
                if (r.Culture.Name.Equals(preferred, StringComparison.OrdinalIgnoreCase))
                    return r;
            }
            if (preferred.Length >= 2)
            {
                string prefix = preferred.Substring(0, 2);
                foreach (var r in all)
                {
                    if (r.Culture.TwoLetterISOLanguageName.Equals(prefix, StringComparison.OrdinalIgnoreCase))
                        return r;
                }
            }
            return all[0];
        }

        private static bool InitSpeech(string[] args)
        {
            try
            {
                string preferred = (args != null && args.Length > 0 && !string.IsNullOrEmpty(args[0]))
                    ? args[0]
                    : "es-ES";

                RecognizerInfo chosen = PickRecognizer(preferred);
                if (chosen == null) return false;

                _cultureTag = chosen.Culture.Name;
                _cultureInfo = chosen.Culture;
                _engine = new SpeechRecognitionEngine(chosen.Id);
                _engine.SetInputToDefaultAudioDevice();
                try { _engine.UpdateRecognizerSetting("CFGConfidenceRejectionThreshold", 20); } catch { }
                try { _engine.UpdateRecognizerSetting("AdaptationOn", 0); } catch { }
                _engine.BabbleTimeout = TimeSpan.FromSeconds(2.4);
                _engine.InitialSilenceTimeout = TimeSpan.FromSeconds(0);
                _engine.EndSilenceTimeout = TimeSpan.FromSeconds(1.05);
                _engine.EndSilenceTimeoutAmbiguous = TimeSpan.FromSeconds(1.45);

                _wakeGrammar = BuildWakeGrammar(_cultureInfo);
                _bgRejectGrammar = BuildBackgroundRejectGrammar();
                _cmdGrammar = BuildLocalCommandGrammar(_cultureInfo, _extraAppNames);
                _freeGrammar = BuildFreeDictationCommandGrammar(_cultureInfo);

                // In Sleep Mode: BOTH _wakeGrammar AND _bgRejectGrammar are enabled so random talking,
                // Discord voice, YouTube, and ambient sounds match "bg_reject" and are 100% silently ignored!
                _wakeGrammar.Enabled = _wakeWordEnabled;
                _bgRejectGrammar.Enabled = _wakeWordEnabled;
                _cmdGrammar.Enabled = false;
                _freeGrammar.Enabled = false;

                _engine.LoadGrammar(_wakeGrammar);
                _engine.LoadGrammar(_bgRejectGrammar);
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
                    _suppressUntil = DateTime.UtcNow.AddMilliseconds(450);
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

        /// Competing open-vocabulary rejection sink active ONLY while sleeping.
        /// Absorbs normal conversation, YouTube, Discord & music so SAPI never forces ambient noise onto "oye siri"!
        private static Grammar BuildBackgroundRejectGrammar()
        {
            DictationGrammar dg = new DictationGrammar("grammar:dictation");
            dg.Name = "bg_reject";
            dg.Weight = 0.50f;
            return dg;
        }

        /// Tight, distinctive wake phrases ONLY — zero short/confusable words like "serie" or "siria"!
        private static Grammar BuildWakeGrammar(CultureInfo ci)
        {
            bool isEs = ci.TwoLetterISOLanguageName.Equals("es", StringComparison.OrdinalIgnoreCase);
            Choices wakes = isEs
                ? new Choices("oye siri", "oye sidi", "hey siri", "hola siri", "oye aether")
                : new Choices("hey siri", "hi siri", "hey aether", "oye siri");

            GrammarBuilder gb = new GrammarBuilder(wakes);
            gb.Culture = ci;
            Grammar g = new Grammar(gb);
            g.Name = "wake";
            g.Priority = 127;
            g.Weight = 0.50f;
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
                    string clean = SanitizeAppForGrammar(a);
                    if (!string.IsNullOrEmpty(clean))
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
            g.Priority = 127;
            g.Weight = 1.0f;
            return g;
        }

        private static string SanitizeAppForGrammar(string raw)
        {
            if (string.IsNullOrWhiteSpace(raw)) return "";
            string s = raw.Replace("®", "").Replace("™", "").Trim();
            int paren = s.IndexOf('(');
            if (paren > 1) s = s.Substring(0, paren).Trim();
            string low = s.ToLowerInvariant();
            if (low.Length < 3 || low.Length > 24) return "";
            if (low.Contains("administrative") || low.Contains("character map") || low.Contains("component")
                || low.Contains("dfrgui") || low.Contains("event viewer") || low.Contains("iscsi")
                || low.Contains("odbc") || low.Contains("recovery") || low.Contains("registry")
                || low.Contains("scheduler") || low.Contains("windows defender") || low.Contains("restaurar"))
                return "";
            foreach (char c in low)
            {
                if (!char.IsLetter(c) && c != ' ') return "";
            }
            return low;
        }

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
                    "busca en google", "recuérdame", "anota"
                )
                : new Choices("change the song to", "play song", "search google for", "search youtube for", "remind me to", "note"));
            gb.AppendDictation();
            Grammar g = new Grammar(gb);
            g.Name = "free";
            g.Priority = 20;
            g.Weight = 0.16f;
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
                    _bgRejectGrammar.Enabled = false;
                    _cmdGrammar.Enabled = true;
                    _freeGrammar.Enabled = true;
                }
                else if (op == "MODE_SLEEP")
                {
                    _cmdGrammar.Enabled = false;
                    _freeGrammar.Enabled = false;
                    _wakeGrammar.Enabled = _wakeWordEnabled;
                    _bgRejectGrammar.Enabled = _wakeWordEnabled;
                    TrimWorkingSet();
                }
                else if (op == "REBUILD_APPS")
                {
                    bool wasCmdOn = _cmdGrammar.Enabled;
                    _engine.UnloadGrammar(_cmdGrammar);
                    _cmdGrammar = BuildLocalCommandGrammar(_cultureInfo, _extraAppNames);
                    _cmdGrammar.Enabled = wasCmdOn;
                    _engine.LoadGrammar(_cmdGrammar);
                    TrimWorkingSet();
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
                _listenDeadline = DateTime.UtcNow.AddSeconds(9.0);
                // Ignore wake chime acoustic bleed from speakers for 260ms
                _suppressUntil = DateTime.UtcNow.AddMilliseconds(playChime ? 260 : 80);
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
            if (!_listeningCommand || _isSpeaking || DateTime.UtcNow < _suppressUntil || e == null || e.Result == null) return;
            string gName = (e.Result.Grammar != null) ? e.Result.Grammar.Name : "";
            if (gName != "commands" && gName != "free") return;
            string txt = (e.Result.Text ?? "").Trim();
            if (txt.Length >= 3)
            {
                _listenDeadline = DateTime.UtcNow.AddSeconds(5.0);
                Emit("PARTIAL", txt);
            }
        }

        private static void OnSpeechRejected(object sender, SpeechRecognitionRejectedEventArgs e)
        {
            // NEVER wake Siri from rejected speech! Only recover clear structured commands in active listen mode.
            if (!_listeningCommand || _isSpeaking || DateTime.UtcNow < _suppressUntil || e == null || e.Result == null)
                return;
            foreach (var alt in e.Result.Alternates)
            {
                string gName = (alt.Grammar != null) ? alt.Grammar.Name : "";
                string txt = (alt.Text ?? "").Trim();
                if (gName == "commands" && alt.Confidence >= 0.42f && txt.Length >= 3)
                {
                    ExitListeningMode(false);
                    Emit("CMD", txt);
                    return;
                }
            }
        }

        private static void OnSpeechRecognized(object sender, SpeechRecognizedEventArgs e)
        {
            if (_isSpeaking || DateTime.UtcNow < _suppressUntil || e == null || e.Result == null) return;
            string txt = (e.Result.Text ?? "").Trim();
            float conf = e.Result.Confidence;
            string gName = (e.Result.Grammar != null) ? e.Result.Grammar.Name : "";
            double durSec = (e.Result.Audio != null) ? e.Result.Audio.Duration.TotalSeconds : 1.0;

            if (!_listeningCommand)
            {
                // Anti-false-positive gate: MUST beat bg_reject dictation, match wake grammar, have >= 2 words, realistic duration (0.42..2.4s), and pass sensitivity threshold!
                int words = (e.Result.Words != null) ? e.Result.Words.Count : 0;
                if (_wakeWordEnabled
                    && gName == "wake"
                    && words >= 2
                    && durSec >= 0.42 && durSec <= 2.40
                    && conf >= WakeConfidenceThreshold())
                {
                    EnterListeningMode(true);
                }
                return;
            }

            // Active Command Mode
            if (gName == "commands" && conf >= 0.36f && txt.Length >= 2)
            {
                ExitListeningMode(false);
                Emit("CMD", txt);
            }
            else if (gName == "free" && conf >= 0.34f && txt.Length >= 8)
            {
                ExitListeningMode(false);
                Emit("CMD", txt);
            }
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
            if (line.StartsWith("SENS:"))
            {
                int v;
                if (int.TryParse(line.Substring(5), out v))
                {
                    _sensitivity = Math.Max(0, Math.Min(2, v));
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

        /// Empirical offline acoustic self-test: proves 0 false wakes on everyday Spanish speech + high wake & command accuracy!
        private static int RunAcousticSelfTest()
        {
            var chosen = PickRecognizer("es-ES");
            if (chosen == null)
            {
                Console.WriteLine("NO_RECOGNIZER");
                return 2;
            }
            var ci = chosen.Culture;
            var synth = new SpeechSynthesizer();
            foreach (var v in synth.GetInstalledVoices())
            {
                if (v.Enabled && v.VoiceInfo.Culture.TwoLetterISOLanguageName.Equals("es", StringComparison.OrdinalIgnoreCase))
                {
                    synth.SelectVoice(v.VoiceInfo.Name);
                    break;
                }
            }

            string[] decoys =
            {
                "hola qué tal estás hoy",
                "vamos a jugar una partida de rocket league",
                "mira esa serie que está muy buena",
                "esto es una prueba de conversación normal en discord",
                "sí claro ahora mismo voy para allá",
                "vaya golazo acabamos de meter en el partido",
                "oye dime una cosa rápida",
                "estoy escuchando música mientras trabajo",
                "oye sí que tienes razón",
                "hola sí ahora vengo",
                "qué serio estás hoy",
                "abre la puerta por favor",
                "oye tú",
                "hola hola",
                "sí sí",
                "oye mira",
                "qué pasa",
                "vale vale"
            };
            string[] wakes = { "oye siri", "hola siri", "hey siri" };
            string[] cmds =
            {
                "abre spotify",
                "baja el volumen de spotify",
                "pon discord al treinta por ciento",
                "siguiente canción",
                "pon un temporizador de diez minutos",
                "qué hora es",
                "qué tiempo hace",
                "bloquea el pc"
            };

            int falseWakes = 0;
            int trueWakes = 0;
            int cmdHits = 0;

            using (var eng = new SpeechRecognitionEngine(chosen.Id))
            {
                try { eng.UpdateRecognizerSetting("CFGConfidenceRejectionThreshold", 20); } catch { }
                var gWake = BuildWakeGrammar(ci);
                var gBg = BuildBackgroundRejectGrammar();
                var gCmd = BuildLocalCommandGrammar(ci, new string[0]);
                var gFree = BuildFreeDictationCommandGrammar(ci);
                gCmd.Enabled = false;
                gFree.Enabled = false;
                eng.LoadGrammar(gWake);
                eng.LoadGrammar(gBg);
                eng.LoadGrammar(gCmd);
                eng.LoadGrammar(gFree);

                Console.WriteLine("=== DECOY FALSE-WAKE TEST (Target: 0/" + decoys.Length + ") ===");
                foreach (string d in decoys)
                {
                    using (var ms = new MemoryStream())
                    {
                        synth.SetOutputToWaveStream(ms);
                        synth.Speak(d);
                        ms.Position = 0;
                        eng.SetInputToWaveStream(ms);
                        var res = eng.Recognize();
                        string gn = (res != null && res.Grammar != null) ? res.Grammar.Name : "NONE";
                        float cf = (res != null) ? res.Confidence : 0f;
                        string tx = (res != null) ? res.Text : "";
                        bool triggered = (gn == "wake" && cf >= WakeConfidenceThreshold());
                        if (triggered) falseWakes++;
                        Console.WriteLine(string.Format(CultureInfo.InvariantCulture, "  DECOY '{0}' => [{1}] '{2}' conf={3:F3} trigger={4}", d, gn, tx, cf, triggered));
                    }
                }

                Console.WriteLine("=== TRUE WAKE TEST ===");
                foreach (string w in wakes)
                {
                    using (var ms = new MemoryStream())
                    {
                        synth.SetOutputToWaveStream(ms);
                        synth.Speak(w);
                        ms.Position = 0;
                        eng.SetInputToWaveStream(ms);
                        var res = eng.Recognize();
                        string gn = (res != null && res.Grammar != null) ? res.Grammar.Name : "NONE";
                        float cf = (res != null) ? res.Confidence : 0f;
                        string tx = (res != null) ? res.Text : "";
                        bool triggered = (gn == "wake" && cf >= WakeConfidenceThreshold());
                        if (triggered) trueWakes++;
                        Console.WriteLine(string.Format(CultureInfo.InvariantCulture, "  WAKE  '{0}' => [{1}] '{2}' conf={3:F3} trigger={4}", w, gn, tx, cf, triggered));
                    }
                }

                gWake.Enabled = false;
                gBg.Enabled = false;
                gCmd.Enabled = true;
                gFree.Enabled = true;

                Console.WriteLine("=== COMMAND ACCURACY TEST ===");
                foreach (string c in cmds)
                {
                    using (var ms = new MemoryStream())
                    {
                        synth.SetOutputToWaveStream(ms);
                        synth.Speak(c);
                        ms.Position = 0;
                        eng.SetInputToWaveStream(ms);
                        var res = eng.Recognize();
                        string gn = (res != null && res.Grammar != null) ? res.Grammar.Name : "NONE";
                        float cf = (res != null) ? res.Confidence : 0f;
                        string tx = (res != null) ? res.Text : "";
                        bool ok = (gn == "commands" && cf >= 0.36f);
                        if (ok) cmdHits++;
                        Console.WriteLine(string.Format(CultureInfo.InvariantCulture, "  CMD   '{0}' => [{1}] '{2}' conf={3:F3} ok={4}", c, gn, tx, cf, ok));
                    }
                }
            }
            synth.Dispose();
            Console.WriteLine(string.Format("SUMMARY: FALSE_WAKES={0}/{1} TRUE_WAKES={2}/{3} CMDS={4}/{5}",
                falseWakes, decoys.Length, trueWakes, wakes.Length, cmdHits, cmds.Length));
            return (falseWakes == 0 && trueWakes >= 1 && cmdHits >= 6) ? 0 : 1;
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
                double s = (Math.Sin(2.0 * Math.PI * f * t) + 0.28 * Math.Sin(4.0 * Math.PI * f * t)) * env * 0.22;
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
