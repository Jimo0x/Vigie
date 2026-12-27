# Vigie pour Linux / for Linux

**Français** · [English](#english)

Moniteur système natif (Rust, egui, Wayland et X11) pour Debian, Ubuntu, Arch, Omarchy, Fedora et les autres distributions. C’est un programme distinct de l’édition Windows : il est plus petit et n’en partage pas le code. Il reprend le design d’Argus : couleurs, disposition, logo.

Au premier lancement, Vigie demande la langue : français ou anglais. Le choix se modifie dans les paramètres, où l’on peut aussi le demander à chaque lancement.

![Choix de la langue au premier lancement](docs/langue.webp)

![Page Performances](docs/performances.webp)

![Page Historique, avec des données d’exemple](docs/historique.webp)

## Fonctions

- **Processus** : par catégorie, en arborescence ou en liste, avec processeur, mémoire, disque, réseau et carte graphique de chacun ; recherche, tri, panneau de détails, arrêt, suspension, reprise, priorité, export CSV.
- **Performances** : processeur, cœurs, mémoire, chaque disque, chaque carte réseau, cartes graphiques, batterie, températures.
- **Historique** : processeur, mémoire, disque, réseau, carte graphique, températures et batterie sur 5 minutes à 7 jours, avec les programmes les plus actifs à chaque instant ; zoom à la molette, choix d’une période dans la frise.
- **Services** : unités systemd du système et de l’utilisateur ; démarrer, arrêter, redémarrer.
- **Connexions** : sockets TCP et UDP avec leur processus.
- **Démarrage** : entrées XDG, à activer ou désactiver.
- **Spécifications** : fiche de la machine, à copier ou à enregistrer en Markdown, sans numéro de série ni adresse.
- **Alertes** : notification quand le processeur, la mémoire ou la température reste au-dessus d’un seuil.

## Installation

| Distribution | Commande |
|---|---|
| Debian, Ubuntu | `sudo apt install ./vigie_*.deb` |
| Arch, Omarchy, Manjaro | `makepkg -si` dans `linux/packaging` |
| Autres | décompresser l’archive `vigie-*-linux-*.tar.gz`, puis `./install.sh` |

Depuis les sources, avec Rust 1.95 ou plus récent :

```sh
cd linux
cargo build --release
./packaging/install.sh        # dans ~/.local ; --uninstall pour retirer
```

## Ligne de commande

```sh
vigie --lang fr --page performance
vigie --specs     # fiche de la machine en Markdown
vigie --json      # un relevé complet en JSON
```

## Limites

- L’usage et la mémoire graphiques sont lus pour AMD (`amdgpu`) et NVIDIA (`nvidia-smi`). Le pilote Intel ne les publie pas dans `/sys` : l’usage affiché est alors celui de vos propres processus.
- Le réseau par processus compte les connexions TCP de vos propres processus, lues avec `ss` (iproute2). Le noyau ne compte pas l’UDP par connexion : une vidéo en QUIC apparaît dans le total, pas dans son processus.
- La carte graphique par processus est lue pour Intel et AMD dans `/proc`, pour NVIDIA avec `nvidia-smi pmon`.
- L’historique s’enregistre tant que Vigie est ouverte, une mesure toutes les 5 secondes, dans `~/.local/share/vigie/history`. Il contient des noms de programmes, sans ligne de commande. Les paramètres le désactivent, le suppriment ou changent sa durée (7 jours par défaut).
- Les sockets des processus d’autres utilisateurs s’affichent sans nom de processus.
- La page Services demande systemd.
- Les programmes lancés par la configuration de Hyprland ou de Sway ne figurent pas dans la page Démarrage.

## English

A native system monitor (Rust, egui, Wayland and X11) for Debian, Ubuntu, Arch, Omarchy, Fedora and other distributions. It is a separate program from the Windows edition: smaller, and sharing none of its code. It keeps the design of Argus: colors, layout, logo.

On its first start, Vigie asks for the language: French or English. The settings change it later, and can have it asked at every start.

### Features

- **Processes**: by category, as a tree or as a list, with the processor, memory, disk, network and graphics use of each; search, sort, details pane, end, suspend, resume, priority, CSV export.
- **Performance**: processor, cores, memory, each disk, each network adapter, graphics cards, battery, temperatures.
- **History**: processor, memory, disk, network, graphics card, temperatures and battery over 5 minutes to 7 days, with the busiest programs at each moment; zoom with the wheel, choose a period in the overview.
- **Services**: the system's and the user's systemd units; start, stop, restart.
- **Connections**: TCP and UDP sockets with their process.
- **Startup**: XDG entries, switched on or off.
- **Specifications**: the machine's sheet, copied or saved as Markdown, without serial numbers or addresses.
- **Alerts**: a notification when the processor, the memory or the temperature stays above a limit.

### Installation

| Distribution | Command |
|---|---|
| Debian, Ubuntu | `sudo apt install ./vigie_*.deb` |
| Arch, Omarchy, Manjaro | `makepkg -si` in `linux/packaging` |
| Others | unpack `vigie-*-linux-*.tar.gz`, then `./install.sh` |

From source, with Rust 1.95 or later:

```sh
cd linux
cargo build --release
./packaging/install.sh        # into ~/.local; --uninstall removes it
```

### Command line

```sh
vigie --lang en --page performance
vigie --specs     # the machine's sheet as Markdown
vigie --json      # one full reading as JSON
```

### Limits

- Graphics usage and memory are read for AMD (`amdgpu`) and NVIDIA (`nvidia-smi`). Intel's driver does not publish them in `/sys`: the usage shown is then that of your own processes.
- Network by process counts the TCP connections of your own processes, read with `ss` (iproute2). The kernel does not count UDP by connection: a video over QUIC is in the total, not in its process.
- Graphics use by process is read from `/proc` for Intel and AMD, with `nvidia-smi pmon` for NVIDIA.
- The history is recorded while Vigie is open, one reading every 5 seconds, in `~/.local/share/vigie/history`. It holds names of programs, no command lines. The settings turn it off, delete it or change how long it is kept (7 days by default).
- Sockets of other users' processes appear without a process name.
- The Services page needs systemd.
- Programs started by the Hyprland or Sway configuration are not on the Startup page.

## Licence / License

[AGPL-3.0-or-later](https://github.com/Jimo0x/Vigie/blob/main/LICENSE). Vigie est dérivé d’[Argus](https://github.com/Ray-lea/Argus), de Ray-lea. / Vigie derives from [Argus](https://github.com/Ray-lea/Argus), by Ray-lea.
