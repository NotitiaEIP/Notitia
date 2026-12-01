# Notitia

Notitia enregistre une réunion, la transcrit et en tire un compte rendu, sans que rien ne sorte de l'appareil : le téléphone en présentiel, l'ordinateur en visio. C'est l'EIP d'une équipe d'Epitech Nice (promo 2028).

| Dossier | Ce qu'il contient |
| --- | --- |
| [`core/`](docs/architecture/coeur-rust.md) | Le cœur Rust : la logique commune à toutes les apps |
| [`mobile/`](mobile/README.md) | L'app Android et iPhone, en Kotlin Multiplatform |
| [`macos/`](macos/README.md) | L'app Mac, en Swift |
| [`desktop/`](desktop/README.md) | L'app Windows et Linux, une interface web dans Tauri |
| [`docs/`](docs/README.md) | Toute la documentation : bien démarrer, le cadre, l'architecture, les décisions |
| [`training/`](training/README.md) | L'atelier qui entraîne les modèles de l'app, en Python |
| [`website/`](website/README.md) | Le site public, en Astro |

Pour lancer l'app Android ou iPhone, une seule commande à la racine : `./notitia`. Pour ouvrir l'atelier d'entraînement : `training/atelier.bat` sous Windows, `training/atelier.sh` sous Linux.

Tu rejoins l'équipe ? Commence par [Bien démarrer](docs/demarrer.md).

Le cadre de l'année est dans [docs/projet/cadre.md](docs/projet/cadre.md).
