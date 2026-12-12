# ADR 0022 : la petite fenêtre d'un enregistrement, au-dessus de la visio

| | |
| --- | --- |
| Statut | Proposée le 11 décembre 2026, acceptée à la fusion de sa PR |
| Modifiée | Le 12 décembre 2026 par T-150 (#384) : point 8, chaque fenêtre n'appelle que les commandes que sa capacité nomme |
| Proposée par | Nathan |
| Relue par | Amine pour l'ordinateur |
| Tâche d'origine | US-74 (#369), epic E7 (#11) |

## Contexte

Sur l'ordinateur, on enregistre surtout des visios. Pendant l'appel, la fenêtre au premier plan est celle de Teams, de Meet ou de Zoom, et celle de Notitia est derrière. La barre d'enregistrement de Notitia est donc cachée au moment où on en a besoin. On ne voit plus que l'enregistrement tourne, et pour faire une pause ou l'arrêter, il faut retrouver Notitia parmi les fenêtres.

Les apps de visio et d'enregistrement règlent ce problème de la même façon : une petite fenêtre reste au-dessus des autres pendant l'enregistrement.

Sous Linux, il y a une difficulté. Ubuntu et Fedora ouvrent par défaut une session **Wayland**, et le protocole de Wayland ne permet à aucune application de se garder au-dessus des autres. Tauri demande bien `always_on_top`, mais GNOME l'ignore pour une fenêtre Wayland. Il ne le respecte que pour une fenêtre X11, y compris celle d'une app qui passe par XWayland.

## Décision

| # | Sujet | Décision |
| --- | --- | --- |
| 1 | Forme | Une deuxième fenêtre Tauri, `floating`, déclarée dans `tauri.conf.json` et cachée au lancement. Elle n'a pas de cadre, elle est toujours au-dessus, visible sur tous les bureaux, absente de la barre des tâches. Elle mesure 272 × 52 points |
| 2 | Quand elle se montre | Quand un enregistrement est en cours, en pause ou interrompu, **et** que la fenêtre principale n'est pas au premier plan. Le côté Rust décide (`host/src/floating.rs`, testé sans fenêtre), à partir de deux choses qu'il voit déjà : les événements `recorder` du cœur et le focus de la fenêtre principale. L'interface de la fenêtre principale n'y prend aucune part |
| 3 | Quand elle se cache | Quand la fenêtre principale revient au premier plan, quand l'enregistrement s'arrête, et quand il échoue : l'échec s'explique dans la fenêtre principale. Les deux barres ne sont donc jamais à l'écran en même temps |
| 4 | Ce qu'elle montre | L'état (point rouge, pause ou alerte), la durée, le niveau du son, puis un bouton Pause ou Reprendre et un bouton Arrêter. Jamais de texte de la réunion (règle 1) |
| 5 | Ce qu'elle fait | Elle envoie `pause`, `resume` et `stop` par la commande `recording_command`, la même que la barre de la fenêtre principale. Un clic sur la durée ramène la fenêtre principale (`main_front`). Elle **n'ouvre jamais le cœur** : elle écoute l'événement `core`, et ne retient que `recorder` |
| 6 | Le focus | Elle ne prend jamais le focus (`focusable: false`) : un clic sur Pause laisse le clavier à la visio |
| 7 | Le déplacement | Sans cadre, elle se déplace par tout ce qui n'est pas un bouton, grâce à la commande `floating_drag`. Elle apparaît la première fois en bas à droite de l'écran de la fenêtre principale, là où une visio a le moins de boutons. Ensuite, elle revient là où l'utilisateur l'a laissée, jusqu'à la fermeture de l'app |
| 8 | Ses droits | Une capacité à elle, `capabilities/floating.json`, qui lui permet d'écouter les événements et d'appeler trois commandes de l'app : `recording_command`, `floating_drag` et `main_front`. Elle n'a aucun droit sur les fenêtres. `src-tauri/build.rs` liste les commandes de l'app, sans quoi Tauri les ouvre toutes à chaque fenêtre : elle ne peut ni ouvrir le cœur, ni lire une réunion, ni demander le QR du lien |
| 9 | Linux sous Wayland | L'app entière passe par XWayland (`GDK_BACKEND=x11`). Ce réglage n'est posé que si la session est Wayland, que XWayland est là (`DISPLAY`) et que l'utilisateur n'a pas choisi lui-même un `GDK_BACKEND`. Pour revenir à Wayland : `GDK_BACKEND=wayland`, et la petite fenêtre ne reste alors plus au-dessus |
| 10 | Fermeture | Fermer la fenêtre principale ferme aussi la petite fenêtre. Sinon, une fenêtre cachée garderait l'app ouverte sans rien pour la quitter, et le cœur ne serait pas fermé |

## Options écartées

| Option | Pourquoi non |
| --- | --- |
| Laisser l'interface de la fenêtre principale décider quand montrer la petite | Une fenêtre réduite ou cachée peut voir ses scripts ralentis par WebKit. Le côté Rust reçoit déjà le focus et les événements du cœur, sans dépendre d'une page |
| Créer la petite fenêtre au premier enregistrement | Elle manquerait les événements qui précèdent son chargement, et devrait demander l'état à quelqu'un. Créée au lancement, elle écoute dès le départ |
| Une notification ou une icône dans la zone de notification | Une notification disparaît, et elle n'a ni durée ni bouton Pause. L'icône dépend du bureau (absente de GNOME sans extension) et demande un plugin de plus |
| Rester en Wayland natif | Aucun protocole ne permet de rester au-dessus sous GNOME. KWin et Sway ne le permettent que par une règle que l'utilisateur écrit lui-même |
| La protéger de la capture d'écran, pour qu'un partage d'écran ne la montre pas | Tauri ne sait le faire que sous Windows et macOS. Et la voir dans le partage rappelle aux participants que la réunion est enregistrée |

## Conséquences

- La fenêtre principale ne change pas : elle garde sa barre d'enregistrement.
- Sous Linux, l'app est dessinée par XWayland. Avec une mise à l'échelle fractionnaire (125 %, 150 %), le texte peut être un peu flou si GNOME n'active pas la mise à l'échelle native de XWayland. Le reste (clavier, presse-papiers, micro, trousseau) ne dépend pas du serveur d'affichage.
- La petite fenêtre est une deuxième page web : une vingtaine de lignes de CSS dans `style.css` et une entrée de plus pour Vite (`floating.html`, `src/floating.ts`). Elle coûte une vue WebKit de plus, chargée au lancement.
- Sous Windows, `always_on_top` et `focusable: false` marchent sans réglage. C'est à vérifier sur une vraie machine avec US-72.

## Ce qui reste à vérifier

Sur Ubuntu 26.04 (GNOME, Wayland), pendant un vrai appel Teams dans le navigateur : la petite fenêtre reste au-dessus, se déplace, ne prend pas le focus, et ramène Notitia d'un clic. Le même essai sur Windows 11.
