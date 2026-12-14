# Revue de code — ZeroCart 1.3.1

Revue du 2026-12-15. Aucun fichier de code n'a été modifié : ce document ne consigne que des constats et des
correctifs possibles, avec la ligne exacte (`fichier:ligne`) pour chaque point.

**Portée** : les 5 crates (`zerocart-core`, `zerocart-flashchips`, `zerocart-ui`, `zerocart-app`, `zerocart-send`),
les binaires de `src/bin/`, `packaging/`, `docs/`, `THIRD_PARTY.md`, `Cargo.toml`.

**Méthode** : lecture du source, puis vérification par l'outillage sur la machine de dev :

| Mesure | Résultat |
|---|---|
| `cargo test --workspace --offline` | **319 tests, tous verts** (app 79, core 124, flashchips 38, send 49, ui 27, +2 binaires/doc) |
| `cargo clippy --workspace --all-targets --offline` | 4 avertissements (tous triviaux, voir §6.1) |
| `cargo clippy -p zerocart-app --features desktop` | 1 avertissement (`duplicated_attributes`, `gh0st.rs:6` + `main.rs:11`) |
| `cargo fmt --all --check` | 1101 diffs, 521 lignes de plus de 120 colonnes → le code est mis en forme à la main |
| Volume | 66 fichiers `.rs`, 22 112 lignes |

Ce qui est déjà prévu par le propriétaire dans `docs/ROADMAP.md` n'est pas répété ici (traduction des textes de
l'écran de partage, essais LocalSend sur téléphone, écriture de sauvegarde Mega Drive sur cartouche à pile,
nouveaux systèmes). Les renvois sont explicites.

---

## Tableau récapitulatif

| # | Gravité | Point | Où |
|---|---|---|---|
| 1.1 | **haute** | Un `panic!` du worker fige l'interface sans message (thread mort, `try_recv` renvoie `Disconnected`) | `main.rs:333`, `worker.rs:570` |
| 1.2 | moyenne | `unique_path` puis `File::create` : course possible avec le récepteur ZeroSend dans `~/zerocart` | `worker.rs:637, 1192, 1507` |
| 1.3 | moyenne | L'annulation est reconnue par comparaison de chaîne (`e == "cancelled"`) | `worker.rs:1244` |
| 1.4 | moyenne | `Mutex::lock().unwrap()` sur les chemins réseau : un pair qui panique empoisonne le mutex et tue l'UI | `discovery.rs:35,51,57,132` ; `receive.rs:193,207` ; `share.rs:164,248` ; `font.rs:36` |
| 1.5 | moyenne | L'échec de démarrage de ZeroSend ne va que sur `stderr` (invisible sur l'appareil) | `share.rs:251` |
| 1.6 | moyenne | `busy()` ne couvre que `scanning`/`connecting` : analyse, flash série, écriture de sauvegarde ne comptent pas | `app.rs:492` |
| 2.1 | **haute** | `localize_error` reconnaît les erreurs de `zerocart-send` en comparant ~13 messages français | `share.rs:28-78` |
| 2.2 | moyenne | `Error::Planned("{0} : bientôt")` : du français dans le cœur, pour un placeholder devenu inutile | `lib.rs:36`, `krikzz.rs:723` |
| 2.3 | moyenne | `Dev::open` dupliqué et mort (`#[allow(dead_code)]`) | `worker.rs:205` |
| 2.4 | moyenne | Deux chemins de commandes parallèles (`Dev` / `MdState`) et sauvegarde+vérification recopiées 3 fois | `worker.rs:235, 370` |
| 3.1 | moyenne | Noms de fichiers en français codés en dur (`(non vérifiée)`, `cartouche`) | `worker.rs:672, 1484, 1500` |
| 4.1 | moyenne | `on_routed` : `_ => self.dirty = false` avale silencieusement les nouvelles variantes | `app.rs:432, 554` |
| 4.2 | basse | Bloc « aucun fichier dans le dossier » dupliqué | `app.rs:457-470` / `603-615` |
| 4.3 | basse | `ReaderView` reconstruit à la main au lieu de `kit.view()` | `worker.rs:392` |
| 5.1 | moyenne | Le worker (et le chemin Mega Drive) n'a aucun test : 319 tests, aucun sur la distribution des commandes | `worker.rs` |
| 5.2 | moyenne | Aucun test de robustesse sur ce qui lit le réseau (HTTP, paquets MD Dumper) | `http.rs`, `mddumper.rs` |
| 5.3 | basse | Fixtures de test : 4 `dev()` recopiés et 4 simulateurs de transport indépendants | `device.rs:907, 1047, 1096, 1148` ; `krikzz.rs:798`, `chis.rs:386` |
| 6.1 | **haute** | Aucune CI (`.github/` absent) alors que tout est vert et clippy quasi propre | racine |
| 6.2 | moyenne | Pas de `rustfmt.toml` : `cargo fmt` réécrirait 1101 endroits | racine |
| 6.3 | moyenne | Les aides de test (`--png`, `--press`, données factices) sont compilées dans le binaire de série | `main.rs:2, 62-198` |
| 6.4 | basse | `THIRD_PARTY.md` oublie `gh0st.rs` (MIT) | `THIRD_PARTY.md:13`, `gh0st.rs:1` |
| 6.5 | basse | `docs/ROADMAP.md` contient deux affirmations périmées | `ROADMAP.md:8, 67` |

---

## 1. Robustesse et justesse

### 1.1 Un `panic!` du worker fige l'application sans message — **priorité 1**

`worker.rs:570` contient un `unreachable!("the plan is made for the programmer in use")`, et le worker en compte
d'autres formes possibles (`unwrap` sur des invariants, arithmétique sur des tailles lues dans un en-tête). Or la
boucle principale ne surveille jamais la vie du worker :

```rust
// main.rs:333
while let Ok(e) = ev_rx.try_recv() { app.on_event(e); }
```

Si le worker panique, `try_recv` renvoie `Err(Disconnected)`, la boucle `while let Ok` s'arrête sans bruit, et
l'application continue à dessiner un écran qui ne répondra plus jamais : pas de bandeau, pas de message, aucune
touche utile. Sur un appareil sans terminal, c'est indiscernable d'un gel.

Correctifs, du moins intrusif au plus propre :

1. `let _ = std::panic::catch_unwind(AssertUnwindSafe(|| self.dispatch(cmd, &tx)))` autour de l'appel de commande
   dans `Worker::run` (`worker.rs:235`), suivi d'un `Event::Finished(Err(...))` pour que l'UI affiche un bandeau.
2. Dans la boucle principale, traiter `TryRecvError::Disconnected` comme un arrêt propre : bandeau d'erreur puis
   `app.want_quit = true`.
3. Remplacer `unreachable!` par une erreur remontée (`Err(msg::internal_error(l))`) : un binaire de série ne doit
   pas avoir de chemin qui tue un thread.

### 1.2 Course entre le worker et le récepteur ZeroSend sur `~/zerocart`

`unique_path` (`worker.rs:1507-1515`) teste `p.exists()` puis l'appelant ouvre avec `File::create`
(`worker.rs:637` et `1192`), qui **écrase** un fichier apparu entre les deux. Le récepteur ZeroSend écrit dans le
même dossier (`README.md:66`, `~/zerocart`), sur un autre thread, et fait déjà ce qu'il faut
(`receive.rs:81`, `OpenOptions::create_new(true)`, puis boucle `unique_path` à `receive.rs:91-101`).

Conséquence : un fichier reçu par le réseau au moment exact où un dump se termine peut être écrasé sans un mot.
C'est une fenêtre étroite, mais le correctif est court et supprime complètement la classe de bug.

Correctif : remplacer les deux `File::create` par une boucle `OpenOptions::new().write(true).create_new(true)`
qui incrémente le suffixe ` (2)`, c'est-à-dire factoriser `receive.rs:91-101` dans une fonction partagée
(par exemple `zerocart_core::files::create_new_unique(dir, stem, ext)`), utilisée par les deux crates.

### 1.3 L'annulation est reconnue par comparaison de chaîne

```rust
// worker.rs:1244
return Err(if e == "cancelled" { msg::cancelled(l) } else { e });
```

La sentinelle `"cancelled"` est produite à `program.rs:352`, `chis_gb.rs:39` et `chis_gb.rs:137`, et
`share.rs:31` refait la même comparaison pour les erreurs de `zerocart-send`. Or `zerocart-core` possède déjà
`Error::Cancelled` (`lib.rs:38`), qui n'est jamais construit.

Conséquence : le jour où le message change de langue ou de formulation, l'annulation cesse d'être reconnue — le
fichier partiel est bien supprimé (l'appel est avant le `return`), mais l'utilisateur voit un message technique
au lieu de « annulé ».

Correctif : `zerocart-flashchips` renvoie un type d'erreur (`enum FlashError { Cancelled, Chip(&'static str), … }`)
au lieu de `String` (voir aussi §2.6) ; en attendant, exposer `pub const CANCELLED: &str` dans `zerocart-core` et
comparer à cette constante, jamais au littéral.

### 1.4 Mutex empoisonnés sur les chemins réseau

Onze `lock().unwrap()` hors tests, dont `discovery.rs:35,51,57,132`, `receive.rs:193,207`, `share.rs:164,248,573,588,606`
et `font.rs:36`. Un panic dans un thread de connexion (rustls, parsing, allocation) pendant qu'il tient le verrou
empoisonne le mutex ; le thread d'interface panique alors à son tour **au premier `lock()`** — donc au milieu d'un
écran, sans message.

Les données protégées (une `HashMap` de pairs, un `Vec` de messages, un cache de glyphes) ne sont pas corrompues
par un panic : la récupération est sûre.

Correctif : `lock().unwrap_or_else(|e| e.into_inner())`, ou une petite fonction `fn lock<T>(m: &Mutex<T>) -> MutexGuard<T>`
dans un module utilitaire, pour que le choix soit écrit une fois et commenté.

### 1.5 L'échec de démarrage de ZeroSend est invisible sur l'appareil

```rust
// share.rs:251
eprintln!("ZeroSend: cannot start on port {}: {}", e.port, e.detail);
```

`coordination.md` §7.1 documente exactement ce cas : port 53317 occupé, message coupé, cause illisible. Le bandeau
de l'application existe pour ça (`app.banner`), et `Event`/`ShareEvent` savent déjà remonter un état.

Correctif : renvoyer l'échec par l'événement déjà en place (`ShareEvent::Changed` + un champ d'erreur) et afficher
un bandeau court et traduit (« ZeroSend : port 53317 occupé »), la cause système restant dans le journal
(`~/.config/zerocart/error.log`, déjà écrit par `fatal`, `main.rs:203-210`).

### 1.6 `busy()` ne décrit pas l'état réel du worker

```rust
// app.rs:492
pub fn busy(&self) -> bool { self.scanning || self.connecting }
```

`busy()` sert à deux choses : retenir les touches scénarisées (`main.rs:317`) et dire au lien Gh0st que
l'application travaille (`main.rs:321`). Or une analyse CFI, un flash série (`Stage::Batch`), une écriture de
sauvegarde ou un dump Mega Drive sont en cours **sans** que `scanning`/`connecting` soient vrais.

Conséquence : `--press` peut injecter une touche au milieu d'une commande (les tests visuels deviennent
non déterministes), et le lien peut estimer l'application endormie pendant une opération silencieuse et longue.

Correctif : un seul booléen `worker_busy`, positionné à l'envoi de toute `Cmd` qui produira un événement et remis à
zéro à la réception de `Event::Finished`/`Detected`/`Analysis`, et `busy()` = ce booléen.

### 1.7 Divers (bas)

- `worker.rs:372` : `Cmd::Detect { .. }` ignore `dmg` dans le chemin Mega Drive. C'est correct aujourd'hui (pas de
  5 V en MD), mais `..` masquera un futur champ. Écrire `Cmd::Detect { dmg: _ }` avec un commentaire, ou un
  `debug_assert!(!dmg)`.
- `main.rs:317` : `script.pop().unwrap()` après `!script.is_empty()`. Bénin ; `if let Some(k) = script.pop()` dit
  la même chose sans `unwrap`.
- `share.rs:172` : `recv_timeout(ASK_TIMEOUT)` immobilise un thread de connexion TLS pendant que l'utilisateur
  décide (jusqu'à 5 min). C'est le comportement voulu, mais cela consomme un des `MAX_CONNECTIONS` : à commenter
  dans `tls.rs` près de la constante, sinon un futur réglage de `MAX_CONNECTIONS` cassera la réception sans
  explication.

---

## 2. Interfaces entre crates

### 2.1 `localize_error` : couplage par message — **priorité 1**

`share.rs:28-78` traduit les erreurs de `zerocart-send` en comparant les chaînes :

```rust
// share.rs:28
fn localize_error(l: Lang, e: String) -> String {
    if e.contains("port 53317") { … }        // et ~12 autres motifs
```

C'est le point le plus fragile du dépôt : reformuler un message dans `zerocart-send` (ou le traduire, ou ajouter
un préfixe) fait silencieusement retomber l'utilisateur sur le message anglais d'origine, sans qu'aucun test ne
le signale. Le sens de la dépendance est aussi inversé : c'est le crate bas qui devrait porter l'information.

Correctifs possibles, par ordre de préférence :

1. `zerocart-send` expose `pub enum SendError { PortBusy, NoPeer, Declined, Timeout, Tls, Io(io::Error), … }` avec
   `Display` en anglais ; `share.rs` fait un `match` exhaustif sur les variantes. Le compilateur devient le test.
2. À défaut, déplacer la table de correspondance **dans** `zerocart-send`, à côté des messages qu'elle reconnaît
   (un seul fichier à modifier quand un message change), et ajouter un test qui parcourt toutes les erreurs
   connues.

### 2.2 `Error::Planned` : du français dans le cœur, pour un vestige

```rust
// core/src/lib.rs:36
#[error("{0} : bientôt")]
Planned(&'static str),
```

Tout le reste de `zerocart-core` est en anglais (« no answer from the device », « short read: got … »). Cette
variante existe pour le placeholder `KrikzzMd` (`krikzz.rs:723`, `soon()`), que plus personne n'instancie : le
worker ouvre le Mega Drive par `md_connect` (`worker.rs:241`, `734`) et `is_placeholder()` (`reader.rs:50, 91`)
n'est plus appelé que par des tests (`reader.rs:424-428`, `krikzz.rs:1557`).

Correctif : supprimer `KrikzzMd`, `soon()` et `Error::Planned` (le Mega Drive est branché), ou si le placeholder
doit rester pour un futur système, le passer en anglais et documenter qu'il est inutilisé. Gain : ~40 lignes de
`core` en moins et un `impl CartReader` mort en moins.

### 2.3 `Dev::open` dupliqué et mort

`worker.rs:181-217` contient deux constructeurs quasi identiques, dont un seul est utilisé :

```rust
// worker.rs:204
#[allow(dead_code)]
fn open() -> Result<Dev, String> { … }
```

Il porte en plus une erreur en français (`worker.rs:216`, `"lecteur non trouvé"`), invisible parce que la fonction
n'est jamais appelée — mais c'est exactement le genre de texte qui réapparaît le jour où quelqu'un réutilise
`open()`.

Correctif : supprimer `open()` (le `#[allow(dead_code)]` est le symptôme), et vérifier qu'il ne reste aucun autre
`allow(dead_code)` de ce genre — il n'y en a qu'un hors `gh0st.rs`.

### 2.4 Deux distributions de commandes parallèles, et trois fois la même sauvegarde

`Worker::run` (`worker.rs:235`) est un `match` de ~90 lignes qui dispatche vers `Dev`, puis délègue au second
`match` de `md_command` (`worker.rs:370`). Les deux mondes se recoupent par des `if let Some(state) = md.as_mut()`
et un `matches!(cmd, …)` qui doit être tenu à jour à deux endroits (ligne 235 et ligne 372).

Par ailleurs la séquence « sauvegarder ce qui va être écrasé (deux lectures concordantes) → écrire → relire →
comparer » est écrite trois fois : `flash_rom`, `flash_rom_agb`, `md_flash_rom`. C'est le code le plus critique du
produit (il touche à des cartouches irremplaçables) et c'est celui qui a le plus de raisons de diverger.

Correctifs :

- Extraire `fn backup_before_write(&self, read: impl FnMut(&mut dyn Write) -> Result<…>, what: &str) -> Result<PathBuf>`
  et `fn verify_after_write(&self, …)`, appelés par les trois chemins ; les garde-fous (deux lectures, refus si
  elles diffèrent, relecture complète) deviennent alors écrits une seule fois.
- Faire porter à un petit trait interne (`trait Job { fn run(&mut self, cmd: Cmd, tx: &Sender<Event>); }`) la
  distribution GB/GBA d'un côté et MD de l'autre, pour que `Worker::run` ne soit plus qu'une boucle
  `while let Ok(cmd) = rx.recv()` avec deux `impl`. Le `matches!` de la ligne 235 disparaît.

### 2.5 `msg.rs` : bon modèle, quelques fuites

`msg.rs` (760 lignes, 107 fonctions) est le bon endroit pour les textes, et il est utilisé partout
(`loc!` : 114 occurrences dans `msg.rs`, 28 dans `share.rs`, 21 dans `app.rs`). Trois textes visibles lui
échappent encore : `worker.rs:392` (« MD Flasher »), `worker.rs:672`/`1484` (« (non vérifiée) ») et
`worker.rs:1500` (« cartouche »). Voir §3.1 et §4.3.

### 2.6 `zerocart-flashchips` renvoie `Result<_, String>`

Toute la crate perd l'information de cause : impossible de distinguer « annulé », « puce absente », « profil
inconnu », « image trop grande ». Les appelants compensent par des comparaisons de texte (§1.3), et l'UI ne peut
pas choisir un bandeau différent selon la cause.

Correctif : `enum FlashError { Cancelled, NoChip, UnknownProfile, TooLarge { image: usize, chip: usize }, Io(…) }`
avec `Display` en anglais et `From<FlashError> for String` pour ne pas casser les appelants d'un coup.

---

## 3. Internationalisation

### 3.1 Des noms de fichiers en français, quelle que soit la langue

```rust
// worker.rs:1484
fn unverified_stem(stem: &str) -> String { format!("{stem} (non vérifiée)") }
// worker.rs:1500
if t.is_empty() { "cartouche".into() } else { t }
```

Ces chaînes finissent sur la carte SD, dans la liste de l'écran de partage et dans le nom annoncé à LocalSend.
Un utilisateur japonais obtient `Mr. Driller 2 (non vérifiée).sav`.

Deux choix cohérents, à trancher explicitement :

- **Toujours français** (comme le dossier `backups`) : alors documenter le choix dans `README.md` et mettre les
  deux littéraux dans une constante commentée, pour qu'on ne les « corrige » pas par erreur.
- **Traduits** : `loc!(l, fr: " (non vérifiée)", en: " (unverified)", …)` ; attention, le nom de repli
  `"cartouche"` sert aussi de base à `unique_path`, donc les tests `worker.rs:1558` sont à ajuster.

### 3.2 Divers (bas)

- `screens.rs:30` : `_ => "5 V"` en clair, à côté du `loc!` de la branche GBA (`screens.rs:28`). Le texte est
  identique dans les quatre langues, mais la forme devrait être la même des deux côtés.
- Les textes de `share.rs` et `share_screen.rs` ne sont pas dans la table : **déjà dans `docs/ROADMAP.md`**
  (section 4, « Reste »). Ne pas dupliquer ici.

---

## 4. Structure de l'application

### 4.1 `on_routed` : le `_ => self.dirty = false` silencieux

```rust
// app.rs:432 et app.rs:554
_ => self.dirty = false,
```

Deux `match` sur des énumérations d'entrées se terminent par un bras qui remet `dirty` à `false` pour tout ce qui
n'est pas explicitement traité. Ajouter une variante (une touche, un `Flow`) donne une touche qui ne redessine
rien — le symptôme est « l'écran ne réagit pas », sans erreur de compilation. Le commentaire du fichier indique
que `dirty` est le seul mécanisme de rafraîchissement.

Correctifs : énumérer les variantes restantes (`Routed::Repeat`, `Routed::Up(_)`, …) et terminer par
`_ => self.dirty = true`, ou mieux, ne mettre `dirty = false` que dans la branche qui ne change rien de visible et
laisser la valeur par défaut à `true`.

### 4.2 Bandeau « aucun fichier » dupliqué

`app.rs:457-470` et `app.rs:603-615` construisent le même bandeau (`loc!` à quatre langues, extensions jointes par
` / `, dossier de sortie) pour deux chemins différents — le premier envoie en plus `Cmd::Disconnect`. Correctif :
une méthode `fn no_files_banner(&self, exts: &[&str]) -> (String, bool)`, l'appelant décidant de la suite.

### 4.3 `ReaderView` reconstruit à la main

```rust
// worker.rs:392
let reader = ReaderView { name: "MD Flasher".into(), firmware: String::new(), voltage: "" };
```

alors que `MdKit::view()` (`worker.rs:85-91`) fait exactement cela, avec le bon nom et la version du firmware du
MD Dumper. Correctif : `md.kit.view()` — un seul appel, et le nom reste dans `msg.rs`/`MdKit::name()`.

### 4.4 Taille des fichiers (constat, pas reproche)

`app.rs` : 1811 lignes, 102 fonctions, un `App` d'une trentaine de champs ; `worker.rs` : 1596 lignes ;
`msg.rs` : 760. Le découpage par écran existe déjà (`Stage`, `Flow`) et les tests couvrent bien `app.rs` : la
taille est acceptable pour un binaire embarqué, à condition de traiter §2.4 (sinon `worker.rs` continuera de
grossir à chaque système ajouté).

---

## 5. Tests

### 5.1 Le worker n'est pas testé

319 tests, tous verts, mais aucun ne traverse `Worker::run` : les 79 tests de `zerocart-app` portent
essentiellement sur `App` (`app.rs`, 40 tests) et les 5 de `worker.rs` (`worker.rs:1519-1590`) que sur des
fonctions pures (vote entre lectures, sommes de contrôle, `sanitize`/`unique_path`, détection d'en-tête GBA). Le
chemin Mega Drive (`md_command`, `md_flash_rom`, `md_write_save`, `md_analyze`) n'a **aucun** test alors qu'il est
le plus récent et le moins éprouvé sur matériel.

Les traits existent déjà pour cela : `CartReader`, `FlashBus`, `MdProgrammer` sont des traits, et `worker.rs`
manipule `dyn`. Correctif : rendre `Worker` générique sur une fabrique de lecteurs (`trait Opener { fn open(&self, kind) -> Result<Box<dyn …>> }`)
et injecter un faux dans les tests. Couvrir au minimum : annulation pendant un flash, refus si les deux lectures
de sauvegarde diffèrent, nom `(non vérifiée)` (§3.1), et le bandeau d'erreur quand la puce ne répond pas.

### 5.2 Rien ne teste la robustesse de ce qui lit le réseau

`zerocart-send` expose un serveur HTTPS sur le LAN (`receive.rs`, 663 lignes) et `mddumper.rs` décode des paquets
USB de 64 octets venant d'un firmware. Les tests unitaires couvrent les cas nominaux ; il n'y a ni fuzzing ni
test par propriétés sur `http::read_request` (têtes bornées, `Content-Length` menteur, chunks infinis) ni sur le
décodeur de paquets MD Dumper.

Correctif à coût quasi nul : deux cibles `cargo-fuzz` (`fuzz_read_request`, `fuzz_md_packet`), lancées à la main
et non en CI. Les bornes existent déjà dans le code (`MAX_JSON`, tête bornée) : le fuzzing confirmerait qu'elles
sont bien partout.

### 5.3 Fixtures recopiées

`device.rs` a déjà un `pub(crate) mod mock` (`device.rs:741`, `Mock` à `:746`), mais trois de ses modules de test
redéfinissent chacun leur `fn dev()` (`:1047`, `:1096`, `:1148`), et `mock()` lui-même est local à un quatrième
(`:907`). Surtout, quatre simulateurs de transport indépendants coexistent — `krikzz.rs:798`, `mddumper.rs:544`,
`chis.rs:386`, `chis_agb.rs:176` — chacun avec sa propre façon de scripter les réponses.

Correctif : un module `#[cfg(test)] pub mod testing` dans `zerocart-core`, exposant un transport scriptable
(réponses par adresse ou par trame) et les constructeurs `dev()`. Les simulateurs de protocole, eux, doivent rester
distincts (ils simulent des firmwares différents) : c'est le transport, pas la simulation, qui est dupliqué.

---

## 6. Outillage, CI, paquets, documentation

### 6.1 Aucune CI — **priorité 1**

Il n'y a pas de `.github/`. Tout est pourtant prêt : les tests passent hors ligne (319), clippy ne signale que
4 avertissements triviaux, et le build croisé est décrit dans `.cargo/config.toml`.

Workflow minimal suggéré (`.github/workflows/ci.yml`), sur `push` et `pull_request` :

```yaml
- cargo test --workspace --offline            # 319 tests, ~7 s
- cargo clippy --workspace --all-targets --offline -- -D warnings
- cargo clippy -p zerocart-app --features desktop --offline
- cargo build --release -p zerocart-app --target aarch64-unknown-linux-gnu   # attrape les régressions de cross-build
```

Les 4 avertissements par défaut (plus un avec `--features desktop`), une ligne chacun :

| Fichier:ligne | Avertissement |
|---|---|
| `crates/zerocart-ui/src/batch_screen.rs:98` | `manual_range_contains` |
| `crates/zerocart-core/src/savetype.rs:61` | `redundant_guards` |
| `crates/zerocart-flashchips/src/chis_agb.rs:201` | `manual_is_multiple_of` (×2) |
| `crates/zerocart-app/src/app.rs:1655` | `bool_comparison` |
| `crates/zerocart-app/src/gh0st.rs:6` + `main.rs:11` | `duplicated_attributes` (avec `--features desktop`) |

Ajouter aussi un test de fumée visuel : `zerocart-app --png /tmp/x.png --screen readers` échoue si un écran
panique. À conditionner à la présence de la police Noto (l'application sort en `fatal` si elle manque,
`main.rs:218`), donc à lancer dans un job séparé avec `fonts-noto-cjk` installé.

### 6.2 Pas de `rustfmt.toml`

`cargo fmt --check` produit 1101 diffs et 521 lignes dépassent 120 colonnes : le style est manuel, cohérent
(lignes larges, `loc!` sur une ligne par langue) mais non reproductible. Deux issues :

- **Adopter rustfmt** avec un profil proche du style actuel — `max_width = 140`, `use_small_heuristics = "Max"`,
  `fn_call_width = 120`, `struct_lit_width = 80` — formater une fois, puis `cargo fmt --check` en CI. C'est un
  gros diff unique, à faire juste après un tag.
- **Ou l'assumer** : documenter dans `README.md` (section *Build*) que `cargo fmt` n'est pas appliqué, pour qu'un
  contributeur ne produise pas un diff de 1101 lignes.

### 6.3 Les aides de test sont dans le binaire de série

`main.rs:2` documente `--png`, et `main.rs:62-198` contient `demo_share` et `demo_png` : ~140 lignes de données
factices (« MEGA PANG.bin », « Portable de Laurent », « Mr. Driller 2 (non vérifiée).sav ») compilées dans le
binaire installé, avec `--press`, `--exit-after-idle`, `--select`, `--screen`, `--overlay`, `--analysis`,
`--share`, `--help-at`, `--no-sound`, `--reader`, `--system`.

Ces aides sont extrêmement utiles (elles ont visiblement servi à valider chaque écran) : il ne s'agit pas de les
supprimer mais de les conditionner.

Correctif : une feature `demo` (désactivée par défaut, activée par `packaging/` et par les commandes de
vérification), ou `#[cfg(debug_assertions)]` si les captures ne sont prises qu'en `dev`. Corollaire : la ligne
d'usage `main.rs:2` est incomplète (elle ne cite que `--db/--out/--lang/--png/--tab/--reader`) et il n'existe pas
de `--help` ; une liste à jour, imprimée par `--help`, éviterait de relire `main.rs` pour retrouver `--screen`.

### 6.4 `THIRD_PARTY.md` oublie un fichier MIT

`THIRD_PARTY.md:13` liste `crates/zerocart-app/src/{input,fb,screenshot}.rs`, mais `gh0st.rs:1` porte aussi
`SPDX-License-Identifier: MIT` (et le fichier dit « The same file is used by the ZeroStack apps »). Correctif :
ajouter `gh0st.rs` à la liste (le plus simple), ou changer son en-tête si le fichier est réellement GPL ici.

Note liée : `crates/zerocart-ui/Cargo.toml` déclare `license.workspace = true` → `GPL-3.0-or-later`, alors que 5
de ses fichiers sont MIT. C'est exact pour le paquet distribué (GPL), mais si la crate doit être réutilisée
ailleurs (comme `zerostack-cardputer3d` l'est déjà), déclarer `MIT OR GPL-3.0-or-later` sur cette crate précise.

### 6.5 Documentation périmée

- `docs/ROADMAP.md:8` : « aujourd'hui l'application prend le premier lecteur trouvé » — faux depuis l'écran de
  choix du lecteur (`readers.rs`, `screens.rs`).
- `docs/ROADMAP.md:67` : « Le worker ne connaît pas `KrikzzMd` » — faux depuis `worker.rs:241`.
- `coordination.md` (racine) : les points P0 (police) et P1 (`configs/` relatif au dossier courant) sont corrigés
  (`font.rs:15-28` liste six chemins dont Medium ; `configs.rs` résout `$ZEROCART_CONFIGS` →
  `/usr/share/zerocart/configs` → `./configs`), et `iproute2` est bien dans `Depends`
  (`packaging/build-deb.sh:83`). Le document reste utile comme journal : le dater comme tel, ou le déplacer dans
  `docs/`. `flashgbx-rust-lvgl-spec.md` à la racine est une spec, pas un document du projet : même remarque.
- `zerocart-share --serve` écrit dans `~/Downloads` (`zerocart-share.rs:67`) alors que l'application écrit dans
  `~/zerocart` (`README.md:66`). Aligner le défaut du binaire sur celui de l'application (ou documenter l'écart) :
  un dump reçu en ligne de commande n'apparaît pas dans les écrans de flash.

### 6.6 Version et dépendances (constat)

`1.3.1` est cohérent partout (`Cargo.toml`, `app-builder.json`, `CHANGELOG.md`) : ajouter un test qui lit les
trois, ou un `grep` en CI, pour que ça le reste. `Cargo.lock` est versionné (bien pour un binaire) ;
`zerostack-cardputer3d` est épinglé par **tag** (`v0.3.0`) — un tag peut être déplacé, le lock protège le build
local mais pas une reconstruction après `cargo update`. Épingler par `rev` si le dépôt distant peut bouger.

---

## 7. Ce qui est déjà bon (à ne pas casser)

- **Garde-fous d'écriture** : rien n'est écrit sans fichier choisi, confirmation explicite, sauvegarde par deux
  lectures concordantes, relecture complète, refus avant effacement quand l'image dépasse la puce. C'est la
  partie la plus importante du produit et elle est correctement répétée dans les trois chemins (§2.4 : à
  factoriser, pas à simplifier).
- **Messages** : `loc!` force les quatre langues à la compilation (`README.md:75`), ce qui rend une traduction
  manquante impossible — rare et précieux.
- **Erreurs de protocole** : `Error` dans `zerocart-core` est typé et `thiserror`-dérivé ; les bornes de
  `http.rs` (tête, corps, `Content-Length`) sont explicites.
- **Réception ZeroSend** : `.part` puis renommage, SHA-256 vérifié, noms assainis (pas de `..`), jamais
  d'écrasement (`create_new`), une session à la fois. Modèle à suivre pour le reste (§1.2).
- **Tests** : 319 tests sans matériel, dont des simulateurs de firmware (`krikzz.rs`, `mddumper.rs`, `chis*.rs`) ;
  c'est ce qui permet de dire « pas encore essayé sur matériel » sans que ce soit un pari.
- **Licences** : `THIRD_PARTY.md` est précis (FlashGBX, flashkit-md-dotnet, MD_Dumper, ZeroSend, ZeroTag) et
  `packaging/copyright` suit le format Debian.

---

## 8. Ordre suggéré

1. §6.1 (CI) et les 5 avertissements clippy : une heure, et tout le reste devient vérifiable automatiquement.
2. §1.1 (worker qui meurt en silence) et §1.5 (erreur ZeroSend invisible) : ce sont les deux pannes que
   l'utilisateur ne peut pas diagnostiquer sur l'appareil.
3. §2.1 (`localize_error`) et §1.3 (annulation typée) : les deux couplages par chaîne, avant qu'ils ne cassent.
4. §1.2 (course sur `~/zerocart`) et §1.4 (mutex empoisonnés) : petits diffs, classes de bug entières en moins.
5. §3.1 (noms de fichiers) : décision à prendre, puis un diff court.
6. §2.2/§2.3/§2.4 (nettoyage du cœur et du worker) : à faire avant d'ajouter le prochain système, sinon la
   duplication augmente.
7. §5.1 (tests du worker) : le plus gros morceau, à faire avec §2.4 (l'injection devient facile une fois la
   distribution découpée).

---

## Suivi (version 1.4.0, 2026-12-15)

Tous les points sont traités. Ce qui s'écarte de ce que la revue proposait :

- **1.5** : le bandeau « port occupé » existait déjà (`share.rs`) ; seule la cause système manquait au journal, elle y est.
- **1.2** : la fonction partagée est dans `zerocart-core::files` pour le worker. Le récepteur ZeroSend était déjà atomique
  et `zerocart-send` ne dépend pas du cœur : il n'a pas été changé.
- **2.4** : la sauvegarde (`keep_backup`) et la relecture (`read_back`) sont communes ; la règle des lectures de
  sauvegarde reste distincte (deux sur deux en Mega Drive, deux sur trois en GB/GBA), et la relecture GBA reste dans
  `zerocart-flashchips`.
- **5.2** : les cibles de fuzzing tournent sur Rust stable (voir `fuzz/README.md`), et la CI a la version courte sous
  forme de tests. Premier passage : environ 26 millions d'exécutions, aucun plantage.
- **6.2** : style manuel assumé (`rustfmt.toml` désactive `cargo fmt`).
- **6.4** : la licence de `zerocart-ui` n'a pas été changée (certains fichiers sont GPL ; changer de licence revient au
  propriétaire).
- **Non essayé sur matériel** : aucune cartouche ni aucun lecteur n'a servi pour cette version.
