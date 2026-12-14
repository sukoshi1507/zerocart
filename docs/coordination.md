# coordination.md — ZeroCart : analyse et essais sur l'appareil

> **Note historique** (session du 2026-12-01, rangée dans `docs/` le 2026-12-15) : elle ne décrit pas l'état actuel.

> Document de passation pour un LLM partenaire (ou pour l'utilisateur).
> Écrit le 2026-12-01 après une session d'analyse du dépôt et d'essais sur le
> CardputerZero (`sukoshi@192.168.1.149`).
>
> **Règle de cette session : aucun fichier de code n'a été modifié.** Ce
> document ne fait que consigner les constats, les causes et les correctifs
> proposés. Les corrections restent à faire (section 9).

---

## 1. Cible et état de l'installation

| | |
|---|---|
| Machine | `zerosuk0`, Raspberry Pi (aarch64), Debian `rpt-rpi-v8`, noyau 6.18.60 |
| Réseau | `wlan0` 192.168.1.149/24 |
| Écran | `/dev/fb0` (= `/dev/fb_lcd`), `panel-mipi-dbid`, 320×170, 16 bpp, stride 640 |
| Paquet | `zerocart 1.2.3-rev1` (arm64), installé dans `/usr/bin` + `/usr/share/zerocart` |
| Code source | HEAD `a140069` (1.2.3) — **identique au paquet installé** (SHA-256 des 8 binaires = ceux de `dist/deb/ZeroCart_1.2.3_rev1_arm64/`) |
| Lecteurs USB | **aucun branché** (`lsusb` : seulement le hub racine) |

Conséquence : tout ce qui touche à une cartouche (lecture, dump, flash,
sauvegardes, CFI, Mega Drive) n'a **pas** pu être testé sur matériel. Le reste
(démarrage, écrans, clavier, framebuffer, ZeroSend, CLI, gestion d'erreurs) a
été testé.

---

## 2. Méthode

- SSH (`sukoshi@192.168.1.149`), pas de sudo (mot de passe non disponible, et
  inutile ici).
- Rendu hors écran : `zerocart-app --png …` (mode de test prévu par le code).
- Vrai framebuffer : lancement de l'app en tâche de fond, puis lecture de
  `/dev/fb0` convertie en PNG (script Python jetable, RGB565 → PNG) pour voir
  ce que la dalle affiche réellement.
- Pour contourner le problème n°1 **sans modifier le système ni le code** :
  - soit un montage `bwrap` fournissant un `NotoSansCJK-Medium.ttc` temporaire ;
  - soit une **copie** du binaire dans `/home/sukoshi/.zcout/` dont les deux
    chemins de police ont été réécrits (même longueur) vers des copies de
    `NotoSansCJK-Bold.ttc` / `NotoSansCJK-Regular.ttc`.
  Aucune source n'a été touchée ; tous les fichiers temporaires ont été
  supprimés en fin de session (section 10).
- 283 tests unitaires du workspace exécutés sur la machine de dev : **tous
  passent** (`cargo test --workspace --offline`).

---

## 3. Synthèse

| # | Gravité | Problème | Statut |
|---|---|---|---|
| 1 | **P0 — bloquant** | L'application **ne démarre pas** sur l'appareil : police `NotoSansCJK-Medium.ttc` introuvable → sortie immédiate (`rc=1`) | à corriger |
| 2 | P1 | Les outils en ligne de commande cherchent `configs/` **relativement au répertoire courant** → 0 profil de flash, base de jeux absente | à corriger |
| 3 | P3 | Tension « 3,3 V » codée en dur en français dans l'écran des systèmes, toutes langues confondues | à corriger |
| 4 | P3 | Bandeau d'erreur « port 53317 occupé » tronqué, message complet illisible | à améliorer |
| 5 | P3 | `iproute2` (commande `ip`, utilisée par la découverte ZeroSend) n'est pas déclaré dans `Depends` | à vérifier |
| 6 | P3 | Deux instances ZeroCart/LocalSend sur la même machine : la seconde échoue sur « Address already in use » sans nommer le port | comportement attendu, message à améliorer |

---

## 4. Problème n°1 (P0) — l'application ne démarre pas : police Medium absente

### Constat

```
$ zerocart-app
zerocart: Noto Sans CJK not found (looked in /usr/share/fonts/opentype/noto/NotoSansCJK-Medium.ttc, /usr/share/fonts/noto-cjk/NotoSansCJK-Medium.ttc)
$ echo $?
1
```

L'application quitte **avant** d'ouvrir le framebuffer. Lancée depuis APPLaunch,
elle ne doit donc rien afficher du tout (retour immédiat au menu), et le message
part sur un stderr que personne ne voit. Aucun journal (`journalctl`) n'en garde
trace — vérifié.

### Cause racine

`crates/zerocart-ui/src/font.rs` (lignes 13-15) :

```rust
const REGULAR: [&str; 2] = [ ".../NotoSansCJK-Regular.ttc", "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc" ];
const MEDIUM:  [&str; 2] = [ ".../NotoSansCJK-Medium.ttc",  "/usr/share/fonts/noto-cjk/NotoSansCJK-Medium.ttc"  ];
```

`Fonts::load()` (appelé au démarrage, `main.rs`) charge **les deux** fichiers et
échoue si l'un manque.

Or le paquet Debian `fonts-noto-cjk` **ne fournit pas de Medium** :

```
$ dpkg -s fonts-noto-cjk | grep Version
Version: 1:20240730+repack1-1

$ ls /usr/share/fonts/opentype/noto/
NotoSansCJK-Bold.ttc   NotoSansCJK-Regular.ttc
NotoSerifCJK-Bold.ttc  NotoSerifCJK-Regular.ttc
```

`/usr/share/fonts/noto-cjk/` n'existe pas. Un `find / -iname '*NotoSansCJK-Medium*'`
sur l'appareil ne renvoie rien.

Sur la machine de développement (Arch), le fichier existe
(`/usr/share/fonts/noto-cjk/NotoSansCJK-Medium.ttc`, paquet Arch `noto-fonts-cjk`) :
c'est pourquoi le problème n'a jamais été vu en local.

### Pourquoi les tests ne l'ont pas attrapé

Les tests de rendu se contentent de **sauter** quand la police ne charge pas :

- `crates/zerocart-ui/src/lib.rs:405` — `let Ok(fonts) = Fonts::load(Lang::Fr) else { return };`
- idem `screens.rs:149`, `batch_screen.rs:327`, `share_screen.rs:178`.

Sur une machine sans Medium, ces tests « passent » sans rien rendre. Les 283
tests du workspace passent sur cette machine de dev, y compris ceux-là.

### Preuve que c'est bien le seul blocage

Avec un `Medium` fourni (copie de `Bold`), tout le reste fonctionne : 88 écrans
rendus dans les 4 langues, lancement réel sur `/dev/fb0`, navigation, ZeroSend
(section 8). Une fois la police disponible, le binaire installé n'a pas d'autre
défaut bloquant connu.

### Correctifs proposés (non appliqués)

1. **Minimum** : ajouter `Bold` (et éventuellement `Regular`) comme repli de
   `MEDIUM`, dans l'ordre :
   `Medium` → `Bold` → `Regular`. C'est la correction la plus simple et elle
   couvre Debian comme Arch.
2. **Robustesse** : un seul fichier pour Regular et Bold suffirait à démarrer
   (rendu « gras » moins contrasté) plutôt que d'échouer.
3. **Diagnostic** : écrire l'erreur de démarrage dans `~/.config/zerocart/` ou
   le journal (APPLaunch n'affiche pas stderr), et/ou afficher un écran
   d'erreur minimal.
4. **Test** : un test qui échoue si aucun des fichiers de `MEDIUM` n'existe
   **alors qu'une famille CJK est installée**, ou un test en conteneur Debian
   (`zerocart-app --png` doit produire un PNG).
5. **Packaging** : vérifier que `fonts-noto-cjk` reste la seule dépendance
   police ; ne pas dépendre d'un fichier que Debian ne fournit pas.

### Critères d'acceptation

- Sur une installation neuve du `.deb` : `zerocart-app` affiche le splash et
  reste ouvert ; `zerocart-app --png /tmp/s.png --screen splash` renvoie 0.
- En japonais et en chinois, le rendu reste correct (face 2 de la collection).

---

## 5. Problème n°2 (P1) — les CLI cherchent `configs/` dans le répertoire courant

### Constat

```
$ cd ~ && zerocart-flash --probe
0 flash profiles loaded
error: no reader found

$ cd /usr/share/zerocart && zerocart-flash --probe
165 flash profiles loaded
error: no reader found
```

(Le défaut « no reader » est normal ici : aucun lecteur branché. C'est le
nombre de profils qui compte.)

Le paquet installe 167 fichiers dans `/usr/share/zerocart/configs`
(`db_AGB.json`, `db_DMG.json`, `fc_*.txt`), mais les binaires en ligne de
commande prennent `"configs"` **relatif au cwd** par défaut :

| Binaire | Fichier | Ligne |
|---|---|---|
| `zerocart-flash` | `crates/zerocart-flashchips/src/bin/zerocart-flash.rs` | 55 |
| `zerocart-chis-flash` | `crates/zerocart-flashchips/src/bin/zerocart-chis-flash.rs` | 76 |
| `zerocart-chis-gba-flash` | `crates/zerocart-flashchips/src/bin/zerocart-chis-gba-flash.rs` | 40 |
| `zerocart` (GB/GBA) | `crates/zerocart-core/src/bin/zerocart.rs` | 60 (`--db`) |
| `zerocart-chis` | `crates/zerocart-core/src/bin/zerocart-chis.rs` | 75 (`--db`) |

`zerocart-app` fait déjà bien les choses (`main.rs:47-55` : essai
`/usr/share/zerocart/configs`, puis `configs`).

### Impact

- `zerocart-flash --probe` / `--flash-rom` et les deux `zerocart-chis-*-flash` :
  sans profils, la détection ne peut pas identifier la puce → **refus d'écrire**
  (« chip not identified ») même sur une cartouche connue.
- `zerocart --dump-rom x.gba` : sans base, la taille de ROM est inconnue →
  avertissement « unknown cartridge, ROM size is a guess (32 MiB read) » et
  lecture de 32 Mio au hasard, sans vérification CRC.
- `zerocart-chis --gba-dump` : sans base, il refuse carrément
  (« unknown game: the ROM size is not known, refusing to guess »).
- `zerocart --info` affiche « database: no entry for this header (looked in
  configs/db_AGB.json) », ce qui fait croire à une cartouche inconnue.
- Le README documente ces commandes **sans** dire de se placer dans
  `/usr/share/zerocart` ni de passer `--configs`/`--db`.

### Correctif proposé

Une fonction partagée `configs_dir()` (par ex. dans `zerocart-core`) qui renvoie,
dans l'ordre : `$ZEROCART_CONFIGS` → `/usr/share/zerocart/configs` → `./configs`,
et l'utiliser partout (y compris par `main.rs`, pour supprimer le doublon).
Mettre à jour le README si `--configs` reste utile.

### Critères d'acceptation

- Depuis `~` : `zerocart-flash --probe` affiche `165 flash profiles loaded`.
- `zerocart --info` sur une cartouche connue retrouve son entrée de base (plus
  de « no entry […] (looked in configs/…) ») et `zerocart-chis --gba-dump` ne
  refuse plus pour cause de cwd.

---

## 6. Problème n°3 (P3) — « 3,3 V » en dur dans toutes les langues

`crates/zerocart-ui/src/screens.rs:41` :

```rust
System::Gba => "3,3 V",
```

L'écran des systèmes affiche donc « 3,3 V » en anglais, japonais et chinois
(virgule décimale française). Le reste de l'application localise correctement
(`msg.rs:360` : `"GBA, 3.3 V"` / `"GBA、3.3 V"` / `"GBA，3.3 V"`). Vérifié sur
les rendus `ja` et `zh`.

Correctif : passer le libellé par `loc!` (ou réutiliser la chaîne de `msg.rs`).

---

## 7. Problèmes mineurs (P3)

### 7.1 Bandeau « port 53317 occupé » tronqué

Avec le port TCP 53317 occupé, `S` affiche en pied d'écran :

```
démarrage impossible (port 53317 occupé ? ZeroSend ou Local…
```

Le message source (`share.rs:126`) est
`démarrage impossible (port 53317 occupé ? ZeroSend ou LocalSend ouvert ?) : Address already in use (os error 98)` ;
la fin est coupée par l'élision du pied d'écran (la cause système, elle, n'est
jamais lisible). Pistes : message plus court, bandeau sur deux lignes, ou écran
d'erreur dédié. (Le comportement lui-même est correct : l'app reste utilisable,
aucun crash.)

### 7.2 `iproute2` non déclaré

`crates/zerocart-send/src/discovery.rs` exécute `ip -j -4 addr show up` pour
lister les interfaces. Si `ip` manque, la découverte multicast et le scan
renvoient simplement une liste vide (pas d'erreur visible). Sur cette image
`iproute2` est présent, mais le paquet ne le déclare pas dans `Depends`
(`fonts-noto-cjk, alsa-utils` uniquement). À ajouter si l'on veut garantir la
fonction ZeroSend sur toutes les images.

### 7.3 Deux instances sur la même machine

`zerocart-share --serve --bind 127.0.0.1:53318` puis `zerocart-share --send …` :

```
error: cannot start: Address already in use (os error 98)
```

La première instance occupe `0.0.0.0:53317` en UDP (découverte) et en TCP. La
seconde ne peut pas démarrer. C'est cohérent avec le README (« LocalSend must
not be running on the same machine ») et sans impact sur l'usage réel (une
seule instance par appareil). Le message de la CLI (`cannot start: Address
already in use`) ne nomme ni le port ni la piste ; celui de l'écran ZeroSend est
meilleur mais tronqué (7.1). Piste : « port 53317 déjà utilisé (LocalSend ou une
autre instance ZeroCart ?) ».

---

## 8. Ce qui a été testé et fonctionne

Tout ce qui suit a été vérifié sur l'appareil, avec le contournement de police
de la section 2 (donc le code applicatif réel).

### 8.1 Interface

- **88 rendus** PNG : `splash`, `system`, `readers`, `readers-none`,
  `placeholder`, 5 phases série (`batch-*`), 9 écrans ZeroSend, 3 onglets
  (info/actions/tools), overlays confirmation / sélecteur, analyse CFI,
  progression — **× 4 langues** (fr, en, ja, zh). 0 échec.
- **Vrai framebuffer** : lancement réel, splash, écran des systèmes, écran des
  lecteurs avec détection USB en direct (« Aucun lecteur détecté : branchez-en
  un. », ids `1a86:7523` et `0483:0721`), appui sur Entrée sur un lecteur absent
  → pied « GBxCart RW / GBFlash : non branché ».
- **Navigation clavier** : Échap depuis le splash, flèches entre systèmes,
  Entrée vers les lecteurs, Échap en retour, sortie propre (`rc=0`).
- **Persistance de la langue** : `L` écrit `~/.config/zerocart/lang` (`en`),
  relu au lancement suivant.
- **Changement de langue à chaud** : `L` sur l'écran des systèmes passe ici de
  `zh` à `fr`, recharge la face de police (face 2 → face 0), affiche le bandeau
  « Français » et redessine l'écran sans crash.
- **Détection de locale** : `LANG=ja_JP.UTF-8` → interface japonaise ;
  `LANG=C` → français.
- **Mémoire** : ~5 Mio RSS au démarrage (police mappée en mémoire, pages à la
  demande) — conforme à la contrainte de l'appareil.
- `--lang`, `--screen`, `--share`, `--tab`, `--overlay`, `--analysis`,
  `--reader/--system` : tous fonctionnels.

### 8.2 ZeroSend (LocalSend v2)

- Identité auto-signée créée dans `~/.config/zerocart/send`
  (`cert.pem` 0664, `key.pem` 0600), empreinte SHA-256 stable.
- Serveur : écoute **TCP et UDP 53317**.
- `GET /api/localsend/v2/info` → JSON correct
  (`alias":"ZeroCart","deviceModel":"CardputerZero","version":"2.1"`).
- Annonces multicast sur `224.0.0.167:53317` : 3 datagrammes (0 / 0,5 / 1,5 s),
  JSON conforme (`announce` et `announcement` à `true`).
- **Réception de bout en bout** : `prepare-upload` → jeton de session →
  `upload` → fichier écrit avec le bon contenu, `.part` nettoyé, journal
  `request from … / accepted / saved …`.
- **Découverte de bout en bout** : une annonce « Pixel 8 » envoyée sur le
  groupe multicast apparaît bien dans la liste de l'écran ZeroSend
  (« Pixel 8 — 192.168.1.149 Pixel 8 »).
- Écran ZeroSend réel sur la dalle : liste, « Aucun appareil trouvé », saisie
  d'adresse (`A`), pied de page.
- Non testé : l'envoi réel depuis l'application vers un vrai LocalSend, et
  l'acceptation/refus par `Y`/`N` (il faudrait un pair LocalSend sur le réseau).

### 8.3 CLI

- Tous les binaires s'exécutent, affichent leur usage sans argument (`rc=0`),
  et leurs erreurs « pas de lecteur » sont claires, sauf le défaut de
  configuration du n°2.
- `zerocart-md --info` sans programmateur :
  `error: no FTDI programmer found (USB 0403:6001, /dev/ttyUSB*): is it plugged in?`
  (une première exécution avait semblé muette ; reproduit ensuite, message bien
  présent — pas un défaut).
- `zerocart-chis --info` sans lecteur :
  `error: no Chisflash found (USB 0483:0721, /dev/ttyACM*): is it plugged in?`
- Paquet : binaire `static-pie` aarch64, 3,6 Mio, aucun script de maintenance,
  `Depends: fonts-noto-cjk, alsa-utils`.

### 8.4 Aides de test intégrées

`--png`, `--press`, `--exit-after-idle`, `--no-sound`, `--out`, `--db`,
`--reader/--system` sont des aides précieuses ; aucune n'est documentée dans le
README (elles n'apparaissent que dans l'usage de `main.rs` ou le code).

---

## 9. Ce qui reste à faire (quand le code pourra être modifié)

1. **P0** — repli de police (`font.rs`), puis reconstruire et réinstaller le
   `.deb` sur 192.168.1.149 ; vérifier le démarrage réel depuis APPLaunch.
2. **P1** — résolution partagée de `configs/` pour les 5 CLI, mise à jour du
   README.
3. **P3** — « 3,3 V » localisé ; bandeau port occupé ; `Depends: iproute2`
   (si confirmé nécessaire).
4. Tests : conteneur Debian pour `--png` ; test de présence des polices ; test
   CLI « profils chargés depuis `~` ».
5. Quand un lecteur sera branché : rejouer lecture/dump/flash GB, GBA,
   Mega Drive, sauvegardes, mode série — rien de tout cela n'a été exercé ici.

---

## 10. État laissé sur l'appareil

Tous les artefacts de test ont été supprimés : `~/.zcf`, `~/.zcfonts`,
`~/.zcout` (binaire patché, PNG, journaux), `~/.config/zerocart` (langue +
identité ZeroSend créées par les essais) et `~/zerocart`, qui n'existaient pas
avant la session. `/tmp` a été nettoyé. Aucun processus ZeroCart ne tourne.
Aucun fichier de code n'a été modifié (dépôt propre, HEAD `a140069`).

Les captures utilisées pour le diagnostic sont conservées hors du dépôt, sur la
machine de dev, dans `/tmp/opencode/zcshots/`.

---

## 11. Reproductibilité rapide

```sh
ssh sukoshi@192.168.1.149

# Problème n°1
zerocart-app; echo "rc=$?"            # -> "Noto Sans CJK not found …", rc=1
ls /usr/share/fonts/opentype/noto/    # -> Regular/Bold seulement
dpkg -s fonts-noto-cjk | grep Version # -> 1:20240730+repack1-1

# Problème n°2
cd ~ && zerocart-flash --probe            # -> 0 flash profiles loaded
cd /usr/share/zerocart && zerocart-flash --probe   # -> 165 flash profiles loaded

# ZeroSend (une seule instance à la fois)
zerocart-share --list --wait 3
zerocart-share --serve --accept-all --for 10 &
curl -sk https://127.0.0.1:53317/api/localsend/v2/info
```
