# Spécifications / Specifications

[Français](#français) · [English](#english)

## Français

### Compatibilité

| | Windows | Linux |
| --- | --- | --- |
| Systèmes | Windows 10 22H2 (19045) et suivants, Windows 11 | Debian 12, Ubuntu 22.04, Arch, Omarchy et distributions équivalentes |
| Architectures | x64, ARM64 | x86_64 |
| Affichage | Direct3D 11 | OpenGL, sous Wayland ou X11 |
| Paquets | Installeur, exécutable portable | Voir le [README](../README.md#installation) |
| Outils facultatifs | Pilote PawnIO (capteurs du noyau) | systemd (services), polkit (mot de passe), `lspci` (noms des GPU), `nvidia-smi` (GPU NVIDIA), `notify-send` (alertes) |

### Fonctions

| Fonction | Windows | Linux |
| --- | --- | --- |
| Interface en français ou en anglais, choisie au premier lancement | Oui | Oui |
| Langue demandée à chaque lancement | Non | Option |
| Processus : recherche, tri, regroupement, arrêt, priorité | Oui | Oui |
| Suspendre et reprendre un processus | Oui | Oui |
| Courbes : processeur, mémoire, disques, réseau, GPU | Oui | Oui |
| Températures | Oui | Oui |
| Services | Windows | systemd (système et utilisateur) |
| Applications au démarrage | Oui | Entrées XDG |
| Connexions TCP et UDP | Oui | Oui |
| Page Spécifications (Markdown, sans numéro de série) | Non | Oui |
| Alertes de seuil | Non | Oui |
| Relevé JSON en ligne de commande | Non | Oui |
| Historique sur 30 jours, fuites, fichiers verrouillés | Oui | Non |
| Règles automatiques, remplacement du Gestionnaire des tâches | Oui | Non |
| Zone de notification, moniteurs de bureau et de barre des tâches | Oui | Non |

### Données lues sous Linux

| Donnée | Source |
| --- | --- |
| Processus, processeur, mémoire, disques, réseau | `/proc`, `/sys` (crate `sysinfo`) |
| Connexions | `/proc/net/{tcp,tcp6,udp,udp6}` et `/proc/<pid>/fd` |
| Services | `systemctl list-units` |
| Démarrage | `/etc/xdg/autostart`, `~/.config/autostart` |
| GPU NVIDIA | `nvidia-smi` ; une carte en veille n’est pas réveillée |
| GPU AMD | `gpu_busy_percent`, `mem_info_vram_*`, `hwmon` |
| GPU Intel | Nom seulement |
| Matériel, batterie | `/sys/class/dmi/id`, `/sys/class/power_supply` |

Le processus d’une connexion d’un autre utilisateur n’est pas visible sans droits d’administrateur.

## English

### Compatibility

| | Windows | Linux |
| --- | --- | --- |
| Systems | Windows 10 22H2 (19045) and later, Windows 11 | Debian 12, Ubuntu 22.04, Arch, Omarchy and similar distributions |
| Architectures | x64, ARM64 | x86_64 |
| Display | Direct3D 11 | OpenGL, on Wayland or X11 |
| Packages | Installer, portable executable | See the [README](../README.md#installation-1) |
| Optional tools | PawnIO driver (kernel sensors) | systemd (services), polkit (password), `lspci` (GPU names), `nvidia-smi` (NVIDIA GPUs), `notify-send` (alerts) |

### Features

| Feature | Windows | Linux |
| --- | --- | --- |
| French or English interface, chosen at first start | Yes | Yes |
| Language asked at every start | No | Option |
| Processes: search, sort, group, end, priority | Yes | Yes |
| Suspend and resume a process | Yes | Yes |
| Charts: processor, memory, disks, network, GPU | Yes | Yes |
| Temperatures | Yes | Yes |
| Services | Windows | systemd (system and user) |
| Startup apps | Yes | XDG entries |
| TCP and UDP connections | Yes | Yes |
| Specifications page (Markdown, no serial number) | No | Yes |
| Limit alerts | No | Yes |
| JSON reading on the command line | No | Yes |
| 30-day history, leaks, locked files | Yes | No |
| Automatic rules, Task Manager replacement | Yes | No |
| Tray icon, desktop and taskbar monitors | Yes | No |

### Data read on Linux

| Data | Source |
| --- | --- |
| Processes, processor, memory, disks, network | `/proc`, `/sys` (`sysinfo` crate) |
| Connections | `/proc/net/{tcp,tcp6,udp,udp6}` and `/proc/<pid>/fd` |
| Services | `systemctl list-units` |
| Startup | `/etc/xdg/autostart`, `~/.config/autostart` |
| NVIDIA GPU | `nvidia-smi`; a sleeping card is not woken |
| AMD GPU | `gpu_busy_percent`, `mem_info_vram_*`, `hwmon` |
| Intel GPU | Name only |
| Hardware, battery | `/sys/class/dmi/id`, `/sys/class/power_supply` |

The process of another user's connection is not visible without administrator rights.
