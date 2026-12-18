# ADR 0021 : le son de l'ordinateur sous Linux, lu sur le moniteur de la sortie

| | |
| --- | --- |
| Statut | Proposée le 10 décembre 2026, acceptée à la fusion de sa PR |
| Proposée par | Nathan |
| Relue par | Amine pour l'ordinateur |
| Tâche d'origine | US-73 (#161). La preuve de la capture sur les trois systèmes est T-05 (#22), Windows suivra avec US-72 (#160) |

## Contexte

Sur l'ordinateur, une visio s'enregistre sans bot : le micro sur la piste 0, ce que joue l'ordinateur sur la piste 1 ([ADR 0005](0005-audio.md), point 5). Le cœur accepte ces deux pistes et comble de silence celle qui prend du retard sur le micro ([ADR 0006](0006-enregistreur.md), point 11). Jusqu'ici, l'app Windows et Linux n'ouvrait que le micro, sur une piste : la voix des autres participants d'une visio n'était entendue que si le micro la captait dans les haut-parleurs.

Il faut, sous Linux :
- que l'utilisateur n'ait rien à régler : il lance l'enregistrement, puis rejoint sa visio (Teams, Meet ou Zoom, dans le navigateur ou dans une app) ;
- tourner sur les Linux d'aujourd'hui, qui ont PipeWire (Ubuntu depuis 22.10, Fedora depuis 34), comme sur ceux restés sous PulseAudio ;
- ne rien ajouter au build : ni bibliothèque C, ni paquet `-dev` de plus ;
- garder le son de la visio à moins de 100 ms du micro, ce que le cœur ne tient qu'avec des lectures de 40 ms au plus (ADR 0006, point 11).

## Décision

1. **Le moniteur de la sortie par défaut.** PulseAudio, et PipeWire par `pipewire-pulse`, offrent pour chaque sortie une source « moniteur », qui donne ce que joue cette sortie. L'app lit celle de la sortie par défaut, nommée `<sortie>.monitor` (`desktop/host/src/computer.rs`).
2. **Par le protocole de PulseAudio, parlé en Rust.** cpal, qui lit déjà le micro, a un hôte PulseAudio écrit en Rust (feature `pulseaudio` et crate `pulseaudio`, sous MIT), activé sous Linux seulement. Il entre avec trois crates : `pulseaudio`, `futures` et `enum-primitive-derive`. Il parle au serveur de son par son socket Unix local : aucun réseau (règle produit 1), et la crate n'accepte que `unix:` dans `PULSE_SERVER`.
3. **Le micro reste sur ALSA, comme avant.** L'hôte PulseAudio listerait les moniteurs parmi les micros, et changerait le nom du micro choisi dans les réglages. Un moniteur pris pour le micro mettrait la visio deux fois dans la réunion.
4. **Des lectures de 20 ms, en nombres à virgule.** Si on le laisse choisir, le serveur envoie 2 s à la fois, et la visio arriverait 2 s après le micro. L'app demande des tampons de 20 ms. Elle les demande en `f32`, que le serveur produit depuis n'importe quel format : certaines sorties donnent du 24 bits, que la lecture du micro ne connaît pas.
5. **La sortie est suivie.** Une fois par seconde, l'app regarde quelle sortie est celle par défaut. Si elle a changé (casque branché, casque Bluetooth qui passe en mode micro quand la visio ouvre le micro) ou si le flux est tombé, elle ouvre le moniteur de la sortie du moment. Un serveur qui perd une sortie déplace ailleurs les flux qui la lisaient, parfois vers le micro : à chaque changement, le flux d'avant est fermé.
6. **Le nombre de pistes est fixé au départ.** L'app ouvre le moniteur avant de démarrer l'enregistrement : deux pistes s'il s'ouvre, une sinon (pas de serveur de son, pas de sortie, ou Windows d'ici US-72). Une réunion sans le son de l'ordinateur ne porte pas une piste muette de 10,8 Mo par heure.
7. **Le son de l'ordinateur compte à partir du premier son du micro.** Ce que donne le moniteur avant est jeté : il s'ouvre avant le micro, et un micro peut s'ouvrir sans rien donner (un casque Bluetooth en mode A2DP n'a pas de micro). Le cœur rattrape une piste en retard sur le micro, jamais une piste en avance. Et un micro qui ne donne rien ne laisse aucune réunion, même si l'ordinateur joue, comme sur le téléphone ([ADR 0006](0006-enregistreur.md), point 4).
8. **La fenêtre est prévenue.** L'app envoie `{"type":"computerSound","heard":true}` (ou `false`) au départ, à chaque reprise, et quand la sortie ne peut plus être lue puis l'est de nouveau. La barre d'enregistrement affiche « Son de l'ordinateur », ou « Micro seul » sur fond orange. Perdre le son de l'ordinateur n'interrompt pas la réunion : le micro continue, et le cœur comble la piste de silence.
9. **En pause, tout est fermé**, le moniteur comme le micro : une réunion en pause n'écoute rien. À la reprise, le micro se rouvre d'abord, puis le moniteur.

## Options écartées

| Option | Pourquoi pas |
| --- | --- |
| L'hôte PipeWire de cpal (feature `pipewire`) | Il suit seul la sortie par défaut, mais il lie `libpipewire` : un paquet `-dev` de plus et `clang` pour bindgen, sur chaque poste et dans la CI. Il ne marche pas sous PulseAudio |
| Une source virtuelle mélangeant micro et sortie (`pactl load-module module-null-sink`…) | Des commandes à taper par l'utilisateur, une seule piste, et un réglage du système qui reste après l'app |
| Le portail de capture de `xdg-desktop-portal` | Il ne donne que l'image, pas le son |
| Écouter les événements du serveur plutôt que regarder chaque seconde | cpal ne les expose pas. Une question par seconde sur le socket local ne coûte rien |
| Toujours deux pistes | Une piste muette quand l'ordinateur ne peut pas être lu |

## Résultat

Mesuré le 10 décembre 2026 sur Ubuntu 26.04.1 LTS, PipeWire 1.6.2 avec `pipewire-pulse`, avec le test lancé à la main `what_the_computer_plays_is_read_in_reads_of_40_ms_at_most` (`cargo test -p notitia-desktop-host -- --ignored computer`), pendant qu'un son de 440 Hz jouait :
- 150 lectures en 3 s, toutes de 640 octets, soit 20 ms à 16 kHz ;
- sans rien qui joue, le flux continue et donne du silence ;
- le volume de la sortie s'applique en partie à ce qui est lu : sortie coupée, le son arrivait 20 dB plus bas qu'il n'était joué.

Les tests de `desktop/host` (`cargo test -p notitia-desktop-host`) vérifient le reste avec un faux micro et un faux ordinateur : les deux pistes, le micro seul quand l'ordinateur ne s'ouvre pas, le son jeté avant le premier son du micro, aucune réunion quand le micro ne donne rien, la pause et la reprise, et le son de l'ordinateur perdu puis retrouvé. L'essai de bout en bout avec une vraie visio est décrit dans `desktop/README.md` (« Enregistrer une visio »).

## Conséquences

**Ce qu'on gagne.** Une visio s'enregistre d'un clic, sans bot ni réglage, et les voix des participants arrivent sur leur propre piste : le cœur les a dès aujourd'hui, mélangées, pour la transcription et la réécoute, et la séparation des locuteurs pourra s'en servir.

**Ce qu'on paie.**
- Tout ce que joue l'ordinateur est enregistré, une notification ou une vidéo lancée pendant la réunion comprises. La barre d'enregistrement le dit.
- Une visio qui joue sur une autre sortie que celle par défaut (un casque choisi dans les réglages de Teams) n'est pas entendue.
- Avec des haut-parleurs, le micro entend aussi la visio, qui se retrouve deux fois dans le mélange, à quelques dizaines de millisecondes d'écart. Un casque l'évite.
- Après un changement de sortie, il peut manquer jusqu'à une seconde de son de l'ordinateur, que le cœur remplace par du silence.
- Baisser le son de l'ordinateur baisse aussi la visio enregistrée.

**Ce qui reste ouvert.**
- Windows (US-72, #160) : l'hôte WASAPI de cpal lit une sortie en boucle (loopback) quand on l'ouvre comme une entrée. Il suffira de brancher `Capture::computer` dessus.
- Le Mac (US-71, #36) : ScreenCaptureKit, dans l'app Swift.
- Vérifier sur Fedora (critère d'US-73) et sur un Linux resté sous PulseAudio.
- Choisir dans les réglages la sortie à lire, si la sortie par défaut ne suffit pas.
