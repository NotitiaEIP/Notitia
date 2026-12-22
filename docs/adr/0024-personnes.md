# ADR 0024 : le cœur dit qui est qui, et chaque app colore les personnes comme lui

| | |
| --- | --- |
| Statut | Proposée le 17 décembre 2026, acceptée à la fusion de sa PR |
| Modifiée | Le 21 décembre 2026 par T-165 (#419), qui reprend T-167 (#421) : l'événement ne dit plus que ce qui change, et une synchronisation ou un fichier lu fait la table une fois, à la fin (points 8 et 13, la mesure) |
| Proposée par | Clément |
| Relue par | Alexandre pour le cœur |
| Tâche d'origine | T-162 (#416), première des cinq tâches de T-61 (#192) |

## Contexte

`DESIGN.md` (« Les locuteurs ») veut qu'une personne garde la même couleur partout, dans chaque réunion, compte rendu, action et recherche. Avant cette décision, trois apps en tenaient trois règles :

- **Le téléphone**, en Kotlin (`PersonColors`), suivait `DESIGN.md` : neuf couleurs, dans l'ordre où chaque prénom apparaît, de la réunion la plus ancienne à la plus récente. Il calculait la clé d'une personne (`personKey`) avec sa propre table d'accents.
- **L'ordinateur** colorait sept voix, réunion par réunion, sans rien suivre d'une réunion à l'autre.
- **La coque SwiftUI de l'iPhone** prenait six couleurs du système, choisies par le chiffre de « Locuteur 3 ».

La clé d'une personne était aussi écrite deux fois, en Rust et en Kotlin. Seules les paires de `board.json` les tenaient ensemble (ADR 0017, « Ce qui reste ouvert »). Et l'orthographe d'un prénom tapé (`knownSpelling`) n'existait que sur le téléphone : sur l'ordinateur, « clement » restait « clement » à côté de « Clément ».

## Décision

| # | Sujet | Décision |
| --- | --- | --- |
| 1 | Une seule clé | `core/src/people.rs`. La règle de l'ADR 0017 (point 6) ne change pas : espaces repliés, minuscules, puis les lettres à marque de la même table. Le Kotlin perd `personKey` et sa table, et `board.json` perd ses paires |
| 2 | Le rang d'une personne | Les réunions se lisent de la plus ancienne à la plus récente : `startedAt`, puis l'identifiant, ce qui rend l'ordre total. Dans chacune, on lit les locuteurs dans l'ordre, puis les responsables des actions écrites. Une clé vue pour la première fois prend le rang suivant, modulo 9 (`PERSON_COLOURS`, le nombre de `DESIGN.md`). Le cœur donne un rang, jamais une couleur : la palette est celle du thème de chaque app, en clair et en sombre |
| 3 | Ce qui compte | Toutes les réunions que le cœur tient. Les exemples et la corbeille comptent, comme sur le téléphone jusqu'ici : jeter une réunion ne fait changer de couleur personne. La réunion qu'on enregistre compte aussi, mais elle ne nomme personne avant d'être finie. Un nom vide ou fait d'espaces n'est personne |
| 4 | `colours` | Chaque orthographe que les réunions tiennent, telle qu'elle est écrite, avec le rang de sa personne. Il sert aux vues qui mêlent les réunions : cartes de personne, responsables d'une action, sources d'une réponse |
| 5 | `meetings` | Pour chaque réunion qui nomme quelqu'un, `[{name, colour, otherSpellings?}]` : une entrée par personne, dans l'ordre de ses noms, avec la première orthographe de la réunion. Chacun garde son rang, sauf si une personne avant lui l'a déjà pris dans cette réunion : il prend alors le suivant libre. Au-delà de neuf personnes dans une réunion, les rangs reviennent, et les initiales départagent. `otherSpellings` donne les autres orthographes de la même personne dans la réunion, par exemple « Clement » écrit par le modèle à côté de « Clément » qui a parlé. Il n'apparaît que s'il en existe. Une app trouve ainsi le rang de n'importe quel nom de la réunion sans calculer de clé |
| 6 | Les prénoms proposés | Ceux de la liste d'une réunion, dans son ordre : ses locuteurs, puis ses autres responsables. Cette liste remplace `ownerChoices`. Un nom pris dans une autre réunion n'est jamais proposé (règle produit 4) |
| 7 | L'orthographe d'un responsable | `SetOwner` nettoie le prénom tapé, puis lui donne l'orthographe que la réunion a déjà pour la même clé. Il cherche d'abord dans les locuteurs, puis dans les responsables des autres actions. Le responsable de l'action elle-même n'est pas consulté : un nom mal écrit peut se réécrire. Un responsable reçu par le lien garde l'orthographe de l'appareil qui l'a écrit |
| 8 | L'événement `people` | La table entière au lancement (`whole`), avant `listed`. Ensuite, seulement ce qui change de ce que les apps ont entendu : dans `meetings`, les réunions dont la liste a changé ; dans `gone`, celles qui sortent de la table ; et `colours` entier, seulement si une orthographe a changé de rang. Une app remplace la table à un `whole`, sinon elle retire `gone`, fusionne `meetings` et remplace `colours` s'il est là. Il passe avant un `listed` ou un `changed` qui change la table, et après un `removed`. Ainsi aucune app ne montre un nom sans sa couleur : un locuteur renommé n'apparaît jamais gris, et une réunion retirée ne garde jamais des visages gris le temps d'un événement |
| 9 | Ce qui le refait | Seulement un changement de l'ensemble des réunions, de leurs noms ou de leur début. Une fenêtre entendue, une coche ou un titre ne refont rien, et la table refaite n'est dite que si elle diffère de la dernière. La clé de chaque nom est gardée avec la réunion : refaire la table ne recalcule que celles de la réunion qui change. Rien n'est stocké (`DESIGN.md`) |
| 10 | Le pont | `core/tests/fixtures/bridge/people.json`, relu par les tests Rust, Kotlin (`BridgeContractTest`) et TypeScript (`wire.test.ts`). Les clés JSON sont triées, donc le témoin s'écrit toujours à l'identique |
| 11 | Le téléphone | La session publie la table. L'écran de lancement l'attend, comme il attend le tableau des actions : la liste ne s'ouvre jamais avec des visages gris. Une table vide la remplace si le cœur n'a pas pu ouvrir, ou si l'app n'a pas pu lire celle qu'il a dite : l'écran de lancement n'attend jamais pour rien. `PersonColors` ne calcule plus rien : il lit la table. Un nom que le cœur n'a pas dit, par exemple un prénom tapé et pas encore enregistré, prend la couleur neutre des actions sans responsable. Les aperçus, qui n'ont pas de cœur, colorent les exemples avec `samplePeople`, écrite à la main. `RustBoardTest` la tient égale à ce que le cœur calcule |
| 12 | L'iPhone et l'ordinateur | Les neuf couleurs de `DESIGN.md`, au rang du cœur. La coque SwiftUI colore le locuteur d'une ligne de transcription avec le rang de sa réunion, au lieu de lire le chiffre de son étiquette. L'ordinateur fait de même, au lieu de colorer une voix |
| 13 | Une synchronisation | Une connexion qui reçoit des réunions, ou un fichier lu, les rassemble (`Library::gather`, une garde tenue de la première réunion reçue à la fin, même coupée). Pendant ce temps, chaque réunion reçue est dite avec ses personnes, au coût de ses seuls noms : chacune garde son rang connu, et une personne vue pour la première fois prend le rang suivant. Les orthographes nouvelles sont dites dans `colours` avec elle, si bien qu'aucun nom ne paraît sans sa couleur. À la fin, la table est faite une fois, et seul ce qu'elle change est dit. Les couleurs provisoires peuvent alors bouger une fois, quand une réunion plus ancienne a fait passer quelqu'un devant |

## Options écartées

| Option | Pourquoi non |
| --- | --- |
| Chaque app calcule ses couleurs, comme jusqu'ici | Trois règles et trois couleurs pour une même personne. Une correction se fait à un endroit et s'oublie aux autres |
| Le cœur donne une couleur plutôt qu'un rang | La couleur dépend du thème, clair ou sombre, et de la charte de chaque app. Le cœur rend des données, jamais du style |
| La liste d'une réunion portée par `changed` | Une réunion plus ancienne qui gagne un nom décale le rang de toutes les autres : c'est la table entière qui change |
| La clé avec chaque nom, et la couleur calculée par l'app | La règle « deux personnes d'une réunion n'ont jamais la même couleur » resterait écrite dans chaque app |
| Sortir la corbeille du calcul | Jeter une réunion ferait changer de couleur des personnes dans les autres |
| Suivre la voix ou l'étiquette du locuteur | Règle produit 4 : on suit le prénom écrit. Une étiquette brute (« Locuteur 2 ») reste donc sans couleur |
| La table entière à chaque changement, comme jusqu'à T-165 | Une première synchronisation coûtait le carré du nombre de réunions reçues (voir la mesure) |
| Faire la table une fois à la fin, sans rien dire avant | Une réunion reçue paraîtrait le temps de la synchronisation avec des visages gris |
| Retenir les rangs d'une fois sur l'autre, pour qu'ils ne bougent jamais | Il faudrait stocker une table de prénoms, que la règle produit 4 et `DESIGN.md` excluent |

**Les écarts avec le Kotlin remplacé**, voulus :
- Les responsables entrent aussi dans la règle de la réunion. Un responsable qui n'a pas parlé ne partage plus la couleur d'un locuteur de la même réunion : `DESIGN.md` le dit de toutes les personnes.
- « Clément » et « clement » ne sont plus proposés tous les deux.
- À `startedAt` égal, l'identifiant départage, et non plus l'ordre de la liste.
- Le responsable de l'action elle-même n'impose plus son orthographe : « clement » peut se réécrire « Clément ».

## Conséquences

- **Règle produit 1** : `People`, `PeopleChange` et `Named` n'ont pas de `Debug` hors des tests. Aucun nom ne peut finir dans un journal.
- **Règle produit 4** : la table ne suit que le prénom écrit, réunion par réunion, et ne garde rien de la voix. Elle se refait à chaque lancement et n'est jamais stockée.
- Un nouvel événement au lancement, avant `listed` : les tests qui comptaient les événements du lancement en comptent un de plus.
- Les visages d'une carte du téléphone gardent leurs couleurs. Seule exception : le premier écart ci-dessus.
- Une personne qu'une réunion fait passer à la couleur suivante, parce qu'une autre de la réunion avait déjà la sienne, a cette couleur dans les vues de cette réunion : sa carte, son compte rendu, sa transcription. Dans les vues qui mêlent les réunions, comme l'onglet Actions, elle garde la sienne. Cela n'arrive qu'au-delà de neuf personnes en tout, et le premier écart le rend un peu plus fréquent.
- **Sur l'iPhone, les couleurs de la transcription changent** : les neuf de `DESIGN.md` remplacent six couleurs du système. Une étiquette brute n'a plus de couleur. C'est vérifié par le job `ios` de la CI seulement : l'équipe n'a pas encore de Mac pour le regarder.
- **Sur l'ordinateur, une étiquette brute n'a plus de couleur non plus.** Seule la palette des locuteurs change, et rien d'autre du style. T-146 (#377) passe l'app au violet de Notitia.

## La mesure

`cargo run --release --example board` fabrique des réunions de 2 à 6 locuteurs, pris dans une équipe de 12 prénoms et 60 invités, et de 8 ou 10 actions, presque toutes avec un responsable. Chaque réunion nomme environ neuf personnes, deux fois plus qu'une vraie. On mesure trois choses : la table faite au lancement (`People::of`), la taille de l'événement, et une première synchronisation. Le 17 décembre 2026, avant T-165, celle-ci refaisait et disait la table après chaque réunion reçue. Le médian de trente essais, et sur le Pixel celui de deux séries :

| | Ordinateur | Pixel 10 (Android 17) |
| --- | --- | --- |
| La table de 300 réunions (une année) | 1,1 ms, 78 Ko | 2,0 ms |
| La table de 3 000 réunions | 13,3 ms, 853 Ko | 25 ms |
| 300 réunions reçues une à une | 205 ms, 13 Mo dits en tout | 265 ms |
| 3 000 réunions reçues une à une | 20 s, 1,3 Go dits en tout | 36 s |

Le seuil fixé avant de mesurer, 10 ms sur le Pixel et 300 Ko pour 3 000 réunions, était dépassé deux fois, et une première synchronisation coûtait le carré du nombre de réunions reçues, puisque chacune redisait la table entière.

Le 21 décembre 2026, avec T-165, la synchronisation rassemble ses réunions (point 13) :

| | Ordinateur | Pixel 10 (Android 17) |
| --- | --- | --- |
| 300 réunions reçues en une synchronisation | 2,9 ms, 211 Ko dits en tout | 4,0 ms |
| 3 000 réunions reçues en une synchronisation | 29,7 ms, 1,8 Mo dits en tout | 51 ms, contre 36 s avant |
| Le plus gros événement pendant la synchronisation | 1 Ko | |
| L'événement de la fin, pour 300 et 3 000 réunions | 86 Ko et 853 Ko | |

Le coût suit le nombre de réunions, et non plus son carré : dix fois plus de réunions coûtent dix fois plus, sur l'ordinateur comme sur le Pixel. La table elle-même, faite au lancement et à la fin d'une synchronisation, reste à 27 ms sur le Pixel pour 3 000 réunions, au-dessus des 10 ms du seuil : une fois chacune, et 2 ms pour une année. Pendant la synchronisation, chaque événement tient en 1 Ko. L'événement de la fin, lui, est presque la table entière : une première synchronisation reçoit les réunions dans un ordre qui n'est pas celui du temps, si bien que la plupart des rangs provisoires bougent une fois. Il se dit une fois par synchronisation, comme la table du lancement, et dépasse le seuil de 300 Ko au même endroit qu'elle, à dix fois l'échelle d'une année. Le dire en moins demanderait de retenir les rangs, que l'option écartée exclut.

## Ce qui reste ouvert

- L'app Mac (`macos/`) garde sa propre `SpeakerPalette`, choisie par l'étiquette, tant qu'elle ne lit pas le cœur.
