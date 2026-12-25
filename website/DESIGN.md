# DESIGN.md du site

Le site a sa propre charte, décrite ici : le `DESIGN.md` de la racine est celui de l'app, et le site n'en garde que la façon d'écrire (le vouvoiement, l'apostrophe typographique, pas d'emoji). Ses couleurs sont « Encre », du noir sur du blanc ; sa police, celle du système ; sa composition, celle d'une page produit inspirée des pages iPhone d'Apple, dont on reprend la retenue et le rythme, jamais l'identité.

| En bref | |
| --- | --- |
| Couleurs | « Encre » : noir sur blanc, en clair par défaut ; le visiteur passe en sombre avec l'icône de l'en-tête |
| Police | Celle du système : SF Pro sur les appareils Apple, Segoe UI sur Windows, Roboto sur Android |
| Page | Blanche, coupée de bandes gris clair sur toute la largeur |
| Titre | Très grand, centré, en 600 et serré, jamais en 700 |
| Produit | Une vraie capture, juste sous ses mots, sans ombre |
| Cartes | Blanches sur une bande, coins de 28, sans ombre ni bordure |
| Accent | Le noir (le blanc en sombre), seulement pour les liens et les boutons d'action |
| Rythme | 90 px entre deux bandes, 20 px entre éléments liés, 28 px dans une carte |

## Les variables

Tout vient de `src/styles/tokens.css`. Le clair est la valeur de `:root` ; le sombre, celle de `:root[data-scheme="dark"]`, posé par l'icône de l'en-tête et gardé d'une visite à l'autre. Le réglage clair ou sombre du système n'y change rien : le site s'ouvre en clair.

| Variable | Rôle |
| --- | --- |
| `--text`, `--text-secondary`, `--text-tertiary` | Le texte, puis le texte d'appoint, puis les mentions les plus discrètes |
| `--accent`, `--on-accent`, `--accent-content`, `--accent-soft` | Le fond d'un bouton plein, son texte, un lien, et le fond d'un bouton discret |
| `--font` | La police du système |
| `--canvas` | Le fond blanc de la page et des chapitres, noir en sombre |
| `--band` | Le fond gris clair d'une bande pleine largeur, et du pied de page |
| `--panel` | Une carte posée sur une bande |
| `--ring` | Le filet de 1 px qui détache un élément sans ombre |
| `--kicker` | Le petit titre au-dessus d'un grand : le nom du produit, le sujet d'un chapitre, le titre d'une carte |
| `--hero` | Le titre de l'accueil, de 40 à 80 px selon la largeur |
| `--statement` | Le titre qui ouvre un chapitre, de 32 à 40 px |
| `--lead` | Le texte sous un grand titre, de 19 à 21 px |
| `--tight` | L'interlettrage des grands titres, -0,015 em |
| `--section-gap` | L'espace en haut et en bas d'une bande, de 64 à 90 px |
| `--element-gap` | L'espace entre éléments liés, 20 px |
| `--panel-padding` | L'intérieur d'une carte, 28 px |
| `--radius-card` | Les coins des cartes et des captures, 28 px |
| `--page-max-width` | La largeur d'une page en bandes, 980 px |
| `--content-max-width` | La largeur d'un texte à lire, 640 px |

## Composer une page

- **Une page en bandes** (`<Base bands>`) alterne `canvas` et `band`, chacune sur toute la largeur, avec son contenu dans un `.page` de 980 px. Une page de texte, comme la confidentialité, garde sa colonne de 640 px.
- **L'ouverture** : le nom en `--kicker`, le titre en `--hero`, une ou deux phrases en `--lead`, puis un bouton et un lien « … › » côte à côte, et la capture du produit juste dessous.
- **Un chapitre sur une bande** : son titre en `--statement` à gauche, un lien « … › » à droite, puis des cartes `--panel`.
- **Un chapitre éditorial** : un petit sujet en `--kicker`, une phrase forte en `--statement` alignée à gauche, un texte en `--lead`, puis la capture.
- **L'en-tête** reste en haut et laisse voir la page en flou derrière lui ; le pied de page est une bande.

## Les formulaires

- **Un champ** : son nom au-dessus en `--label`, 52 px de haut, un filet de 1 px en `--outline`, des coins de `--radius-field`. Une aide en `--callout` dessous, jamais dans le champ.
- **Un choix parmi quelques-uns** : des boutons arrondis de 48 px. Choisi, il passe en noir et ouvre la place d'une coche : la couleur ne le dit jamais seule.
- **Une erreur** : un point d'exclamation dans un rond, un filet plus épais et une phrase qui dit quoi faire. Pas de rouge. Elle n'arrive qu'au premier envoi, puis suit la frappe, et le curseur va au premier champ à corriger.
- **Une confirmation** prend la place du formulaire, en forme de compte rendu : un résumé, puis des actions avec leur responsable et leur échéance. Ses lignes arrivent l'une après l'autre, une seule fois.

## La scène 3D de l'accueil

Sous le titre, un portable, ou un téléphone quand la page est étroite, affiche Notitia. Il s'ouvre en arrivant sous le titre et tourne pour se mettre face au visiteur, puis la vue plonge dans son écran pendant que le compte rendu y défile. Quand l'écran remplit la fenêtre, il devient la page, qui continue de défiler. En remontant, tout repart en arrière.

- **Rien ne bouge seul** : la scène suit le défilement, se penche de quelques degrés vers la souris, et s'arrête avec eux. Pas de rotation automatique ni de vidéo.
- **Une lumière de studio**, faite en code (`src/scripts/studio.js`) : des lampes douces au-dessus, sur les côtés et derrière, jamais en face du visiteur. Le verre noir autour de l'écran y deviendrait blanc.
- **Des appareils génériques**, dessinés en code (`src/scripts/devices.js`) : ni logo ni forme propre à une marque, en graphite en clair et en argent en sombre, selon le choix du visiteur.
- **Un vrai écran** : une capture de l'app, jamais une maquette. Seul le panneau du compte rendu défile, comme dans l'app : la barre latérale et la liste des réunions restent en place.
- **Un raccord sans fondu** : à la fin, l'écran couvre exactement la fenêtre, coins compris, et le compte rendu arrive au bout de son panneau à la vitesse de la page. La page le fait ensuite défiler, comme une zone qui défile passe la main à la page. Sur une fenêtre plus étroite que l'écran, l'écran déborde à gauche et à droite plutôt que de montrer son bord.
- **Jamais en retard à la fin** : la scène suit le défilement avec un léger temps de retard, qui s'annule avant que la page reprenne la main, même en défilant vite.
- **Fluide d'abord** : sur une machine lente, l'image perd en netteté pendant le mouvement, puis la retrouve à l'arrêt.
- **Pour tous** : sans WebGL, ou si le visiteur a demandé moins d'animations, la capture reste à sa place, sans rien télécharger de plus.

## Le mouvement

Le mouvement aide à suivre, jamais il ne décore. Rien ne bouge pour qui a demandé moins d'animations.

- **D'une page à l'autre** : l'en-tête reste en place, la page change en fondu (transitions natives du navigateur, `@view-transition` dans `src/styles/global.css`). Un navigateur qui ne les connaît pas change simplement de page.
- **Au survol** (souris et pavé tactile seulement, un téléphone n'a pas de survol) : un bouton grandit un peu sur un ressort, 3 % pour le bouton noir, 4 % pour le gris, 8 % pour l'icône du mode sombre, qui pivote aussi ; le bouton noir s'éclaircit et prend un anneau de 4 px, le gris fonce ; le soulignement d'un lien monte et apparaît, et le chevron d'un lien « … › » glisse de 4 px vers où il mène.
- **À l'appui** : le bouton s'enfonce à 94 % sur un ressort plus ferme, comme une vraie touche, puis revient. Au changement de mode, la nouvelle icône entre en tournant.
- Tout le mouvement est Motion (licence MIT), dans `src/scripts/motion.js` ; les couleurs du survol sont en CSS, dans `src/styles/global.css`.
- **Au défilement** : un bloc marqué `data-reveal` monte de 24 px en apparaissant, les cartes d'une rangée l'une après l'autre. Ce que le visiteur voit déjà ne clignote jamais, et sans JavaScript tout est là tout de suite.
- **Deux ressorts** pour tout le site : celui du survol et du retour (raideur 420, amortissement 26), qui se pose avec un seul petit dépassement, et celui de l'appui (raideur 700, amortissement 34), plus sec.

## À faire

- Alterner la page blanche et les bandes gris clair : la profondeur vient des surfaces, pas des ombres.
- Montrer le produit en grand, juste sous ses mots : une vraie capture de l'app, aux coins de 28.
- Titrer en 600, serré de -0,015 em, avec `text-wrap: balance` pour équilibrer les lignes.
- Un seul bouton plein par bloc, en noir (en blanc en sombre) ; les autres chemins sont des liens « … › ».
- Séparer par la couleur des surfaces, ou un filet de 1 px quand une capture blanche touche une page blanche.
- Laisser respirer : `--section-gap` entre deux bandes, jamais moins de 64 px.

## À éviter

- Une ombre portée sur une carte, une capture ou un bouton : au survol, le bouton noir prend un anneau net, pas une ombre.
- Un dégradé : la couleur vient du produit.
- Un titre en 700, ou plus grand que `--hero`.
- Une pastille de couleur pour dire un état : le titre de la bande, ou un mot en petit, suffisent.
- Des coins de 8, 12 ou 16 sur les cartes du site : c'est 28.
- Une couleur vive : le site reste en noir et blanc, la couleur vient des captures de l'app.
- Servir SF Pro ou une autre police : on demande celle du système, que l'appareil a déjà. SF Pro n'est pas sous licence pour être copiée sur un site.
- Suivre le réglage clair ou sombre du système : le site s'ouvre en clair, et seul le visiteur le passe en sombre.
- Une police, une image ou un script venus d'un autre site.

## Vérifier une page

Avant une PR qui change une page : la regarder à 360 px de large et sur un écran d'ordinateur, en clair et en sombre, avec le texte du navigateur agrandi à 200 %, et la parcourir au clavier, du lien « Aller au contenu » au pied de page.
