# Confidentialité / Privacy

[Français](#français) · [English](#english)

## Français

Vigie traite sur votre ordinateur les données de processus, de matériel, de connexions et d’utilisation. Les paramètres, l’historique et les journaux y restent. Il n’y a ni télémétrie, ni publicité, ni envoi automatique de rapport de plantage.

### Édition Windows

| Fonction | Connexion et données envoyées | Contrôle |
| --- | --- | --- |
| Mises à jour | Aucune : la recherche de mise à jour est désactivée tant que Vigie n’a pas de clé de signature. | Les nouvelles versions se téléchargent à la main sur GitHub Releases. |
| Pilote PawnIO | Si vous activez les capteurs du noyau et autorisez l’installation, le programme d’installation est téléchargé depuis les publications GitHub officielles de PawnIO. GitHub voit alors votre adresse IP, l’heure et l’adresse du fichier. | Fonction facultative : ne pas l’activer évite tout téléchargement. |
| Liens et signalements | Un lien s’ouvre dans votre navigateur. Vous choisissez ce que vous joignez à un signalement ; un journal peut contenir des chemins où figure votre nom d’utilisateur. | Rien n’est envoyé sans votre action. |

L’accès pour l’IA est désactivé par défaut. Une fois activé, les clients IA du même utilisateur Windows peuvent lire les données de processus, de performances, d’historique, de services et de démarrage, mais ni les lignes de commande, ni les noms de compte, ni les connexions. Voir [AI access](docs/guide/settings/ai-access.md).

### Édition Linux

Elle n’ouvre aucune connexion réseau. Elle lit `/proc`, `/sys` et les outils du système (`systemctl`, `lspci`, `nvidia-smi`, `ss`). L’historique garde sur votre disque, 7 jours par défaut, les mesures et les noms des programmes les plus actifs, sans ligne de commande ; les paramètres permettent de le désactiver ou de le supprimer. Les exports CSV, JSON et Markdown sont écrits sur votre disque ; un export de processus contient les noms d’utilisateur et les lignes de commande. La page Spécifications ne lit ni numéro de série ni adresse.

## English

Vigie handles process, hardware, connection and usage data on your computer. Settings, history and logs stay there. There is no telemetry, no advertising and no automatic crash report.

### Windows edition

| Feature | Connection and data sent | Control |
| --- | --- | --- |
| Updates | None: the update check is off as long as Vigie has no signing key. | New versions are downloaded by hand from GitHub Releases. |
| PawnIO driver | When you turn on kernel sensors and allow the installation, the installer is downloaded from PawnIO's official GitHub releases. GitHub then sees your IP address, the time and the file's address. | Optional: leaving it off avoids any download. |
| Links and reports | A link opens in your browser. You choose what you attach to a report; a log can contain paths with your user name. | Nothing is sent unless you do it. |

AI access is off by default. Once on, AI clients of the same Windows user can read process, performance, history, service and startup data, but no command lines, account names or connections. See [AI access](docs/guide/settings/ai-access.md).

### Linux edition

It opens no network connection. It reads `/proc`, `/sys` and the system's tools (`systemctl`, `lspci`, `nvidia-smi`, `ss`). The history keeps on your disk, for 7 days by default, the readings and the names of the busiest programs, without command lines; the settings turn it off or delete it. CSV, JSON and Markdown exports are written to your disk; a process export contains user names and command lines. The Specifications page reads no serial number and no address.

Contact: [GitHub Issues](https://github.com/Jimo0x/Vigie/issues).
