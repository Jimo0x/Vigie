<div align="center">

<img src="resources/logo.svg" width="96" height="96" alt="">

# Vigie

**Moniteur système natif pour Windows et Linux, en français et en anglais.**

[Français](#français) · [English](#english) · [Spécifications](docs/SPECIFICATIONS.md) · [Publications / Releases](https://github.com/Jimo0x/Vigie/releases)

</div>

> Vigie est dérivé d’[Argus](https://github.com/Ray-lea/Argus), de Ray-lea et de ses contributeurs. L’application Windows est la leur, modifiée ; l’édition Linux est nouvelle.
> Vigie is derived from [Argus](https://github.com/Ray-lea/Argus), by Ray-lea and its contributors. The Windows application is theirs, modified; the Linux edition is new.

## Français

Vigie montre ce qui tourne sur votre ordinateur et ce que cela consomme : processus, processeur, mémoire, disques, réseau, carte graphique, services, connexions et programmes au démarrage. Au premier lancement, il demande la langue : français ou anglais.

### Deux éditions

- **Windows** (`src-gpui/`) : gestionnaire des tâches complet, avec historique sur 30 jours, règles automatiques, capteurs, santé des disques et remplacement du Gestionnaire des tâches.
- **Linux** (`linux/`) : application plus petite, écrite pour ce projet avec le design d’Argus : historique, réseau et carte graphique par processus, services systemd, page Spécifications, alertes de seuil et sorties CSV, JSON et Markdown.

Le détail est dans les [spécifications](docs/SPECIFICATIONS.md).

### Installation

Les fichiers sont sur la page des [publications](https://github.com/Jimo0x/Vigie/releases), avec leurs sommes SHA-256.

| Système | Fichier | Commande |
| --- | --- | --- |
| Windows 10 22H2, Windows 11 | `Vigie_*-setup.exe`, ou `Vigie_*.exe` sans installation | Ouvrir le fichier |
| Debian, Ubuntu | `vigie_*_amd64.deb` | `sudo apt install ./vigie_*.deb` |
| Arch, Omarchy, Manjaro | `vigie-*.pkg.tar.zst` | `sudo pacman -U vigie-*.pkg.tar.zst` |
| Autres distributions | `vigie-*-linux-x86_64.tar.gz` | Décompresser, puis `./install.sh` |

Les programmes Windows ne portent pas de signature de code : SmartScreen affiche un avertissement. Les mises à jour automatiques sont désactivées.

### Compiler

Voir le [guide de développement](docs/development/README.md) et la [page Linux](linux/README.md).

### Ce qui change par rapport à Argus

Modifications faites en décembre 2026 à partir d’Argus 0.9.2 :

- nom, identifiants, service et dossiers de données propres à Vigie ;
- deux langues au lieu de quatorze, choisies au premier écran ;
- édition Linux ;
- mises à jour automatiques, liens communautaires et site web d’Argus retirés.

## English

Vigie shows what runs on your computer and what it uses: processes, processor, memory, disks, network, graphics card, services, connections and startup programs. On its first start it asks for the language: French or English.

### Two editions

- **Windows** (`src-gpui/`): a full task manager, with 30 days of history, automatic rules, sensors, disk health and Task Manager replacement.
- **Linux** (`linux/`): a smaller application written for this project with the design of Argus: history, network and graphics use by process, systemd services, a Specifications page, limit alerts, and CSV, JSON and Markdown output.

See the [specifications](docs/SPECIFICATIONS.md) for details.

### Installation

The files are on the [releases](https://github.com/Jimo0x/Vigie/releases) page, with their SHA-256 checksums.

| System | File | Command |
| --- | --- | --- |
| Windows 10 22H2, Windows 11 | `Vigie_*-setup.exe`, or `Vigie_*.exe` without installation | Open the file |
| Debian, Ubuntu | `vigie_*_amd64.deb` | `sudo apt install ./vigie_*.deb` |
| Arch, Omarchy, Manjaro | `vigie-*.pkg.tar.zst` | `sudo pacman -U vigie-*.pkg.tar.zst` |
| Other distributions | `vigie-*-linux-x86_64.tar.gz` | Unpack, then `./install.sh` |

The Windows programs are not code-signed: SmartScreen shows a warning. Automatic updates are off.

### Building

See the [development guide](docs/development/README.md) and the [Linux page](linux/README.md).

### What differs from Argus

Changes made in December 2026, starting from Argus 0.9.2:

- Vigie's own name, identifiers, service and data folders;
- two languages instead of fourteen, chosen on the first screen;
- the Linux edition;
- Argus's automatic updates, community links and website removed.

## Licence / License

[AGPL-3.0-or-later](LICENSE). © Argus contributors, © 2026 Vigie contributors. Composants tiers / Third-party components: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
