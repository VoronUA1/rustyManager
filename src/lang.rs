//! Interface language and localized wording.
use std::cell::Cell;

// One language per window thread, so tests can exercise different languages independently.
thread_local!(static LANGUAGE: Cell<Lang> = const { Cell::new(Lang::English) });

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    System,
    English,
    Spanish,
    Ukrainian,
}

/// Selects the language. "System" follows the primary language of Windows.
pub fn set(lang: Lang) {
    let lang = if lang == Lang::System {
        let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3FF;
        match id {
            0x0A => Lang::Spanish,
            0x22 => Lang::Ukrainian,
            _ => Lang::English,
        }
    } else {
        lang
    };
    LANGUAGE.set(lang);
}

fn current() -> Lang {
    LANGUAGE.get()
}

pub fn spanish() -> bool {
    current() == Lang::Spanish
}

pub fn ukrainian() -> bool {
    current() == Lang::Ukrainian
}

/// Returns the English, Spanish or Ukrainian wording for an interface string.
pub fn tr(en: &'static str, es: &'static str) -> &'static str {
    if ukrainian() { uk(en) } else if spanish() { es } else { en }
}

fn uk(en: &str) -> &str {
    match en {
        "A document has been downloaded" => "Завантажено документ",
        "Click to open it." => "Натисни, щоб відкрити.",
        "An uninstalled app left files behind" => "Після видалення застосунку залишилися файли",
        "Click to open Uninstall apps." => "Натисни, щоб відкрити розділ видалення застосунків.",
        "There is a new version. Click to see it." => "Доступна нова версія. Натисни, щоб переглянути її.",

        "Copy" => "Копіювати",
        "Copy the picture" => "Копіювати зображення",
        "Save" => "Зберегти",
        "Save the picture" => "Зберегти зображення",
        "Read text" => "Розпізнати текст",
        "Read the text, on this PC" => "Розпізнати текст на цьому ПК",
        "Search web" => "Шукати в інтернеті",
        "Search its text on the web" => "Шукати текст в інтернеті",
        "Sends the text to your browser." => "Передає текст до браузера.",
        "Close" => "Закрити",
        "Text in the picture" => "Текст на зображенні",
        "Reading…" => "Розпізнавання…",
        "Windows has no language for reading text. Add one in Settings > Time & language > Language & region." => "У Windows немає мовного пакета для розпізнавання тексту. Додай його в розділі «Параметри» → «Час і мова» → «Мова та регіон».",
        "The text could not be read:" => "Не вдалося розпізнати текст:",
        "No text was found in that part." => "У цій області тексту не знайдено.",
        "Search and Translate open your browser with the text in the address (the first 1,500 characters)." => "Пошук і переклад відкривають браузер із текстом в адресному рядку (перші 1 500 символів).",
        "Copy all" => "Копіювати все",
        "Translate" => "Перекласти",
        "Drag to choose. Arrows move, Shift + arrows resize, Enter accepts, Esc cancels." => "Перетягни, щоб вибрати область. Стрілки переміщують її, Shift + стрілки змінюють розмір, Enter підтверджує, Esc скасовує.",
        "There is no folder for screenshots." => "Не знайдено папку для знімків екрана.",
        "Screenshot" => "Знімок екрана",
        "Saved as" => "Збережено як",
        "Could not copy:" => "Не вдалося скопіювати:",
        "Could not save:" => "Не вдалося зберегти:",
        "RustyManager: text" => "RustyManager: текст",

        "Temporary files" => "Тимчасові файли",
        "Crash reports" => "Звіти про збої",
        "Only useful to investigate an app failure." => "Потрібні лише для пошуку причин збою застосунку.",
        "Graphics cache" => "Графічний кеш",
        "Made again; the first start may be slower." => "Створюється повторно; перший запуск може бути повільнішим.",
        "Windows temporary files" => "Тимчасові файли Windows",
        "Only the ones left alone for a while." => "Лише ті, до яких давно не зверталися.",
        "Update downloads" => "Завантажені оновлення",
        "Windows downloads again any it still needs." => "Windows повторно завантажить файли, які ще потрібні.",
        "System crash reports" => "Звіти про системні збої",
        "About failures of Windows and its services." => "Містять відомості про збої Windows та її служб.",
        "Memory dumps" => "Дампи пам’яті",
        "Saved after a blue screen, to diagnose it." => "Зберігаються після появи синього екрана для діагностики.",
        "Sign-in, settings and downloads stay." => "Дані входу, налаштування та завантаження залишаються.",
        "Copies of pages. Passwords and history stay." => "Копії вебсторінок. Паролі та історія залишаються.",
        "Recycle Bin" => "Кошик",
        "What you deleted and can still get back." => "Видалені файли, які ще можна відновити.",
        "Cache of" => "Кеш застосунку",
        "Nothing was removed." => "Нічого не видалено.",
        "Removed:" => "Видалено:",
        "in use, so they stay." => "використовуються, тому їх залишено.",
        "changed since the analysis, so they stay." => "змінилися після аналізу, тому їх залишено.",
        "that Windows did not let us remove." => "Windows не дозволила видалити.",
        "Removed as administrator:" => "Видалено з правами адміністратора:",
        " Some files were in use or protected, so they stay." => " Деякі файли використовувалися або були захищені, тому їх залишено.",
        "What needs an administrator was left as it was." => "Елементи, для видалення яких потрібні права адміністратора, залишено без змін.",
        "The part that needs an administrator did not finish." => "Не вдалося завершити частину операції, для якої потрібні права адміністратора.",
        "Nothing is deleted until you tick it and confirm." => "Файли не буде видалено, доки ти не позначиш їх і не підтвердиш дію.",
        "Analyze again" => "Проаналізувати знову",
        "Analyze" => "Аналізувати",
        "of" => "із",
        ". Then Windows asks for an administrator." => ". Після цього Windows запросить права адміністратора.",
        "Deleting…" => "Видалення…",
        "Looking…" => "Перевірка…",
        "Stop" => "Зупинити",
        "There is nothing to clean." => "Немає чого очищати.",
        "Delete…" => "Видалити…",
        "Delete" => "Видалити",
        "Can be removed:" => "Можна видалити:",
        "Untick all" => "Зняти всі позначки",
        "Tick all but the bin" => "Позначити все, крім Кошика",
        "Tick all" => "Позначити все",
        "Apps" => "Застосунки",
        "Browsers" => "Браузери",
        "The shield means it needs an administrator" => "Щит означає, що потрібні права адміністратора",
        "Windows Update is using it now." => "Зараз цей файл використовує Windows Update.",
        "Open now. Close it and analyze again." => "Зараз використовується. Закрий його та повтори аналіз.",
        "Not measured" => "Не виміряно",
        "Needs an administrator." => "Потрібні права адміністратора.",
        "Open the Recycle Bin" => "Відкрити Кошик",
        "Hide the files" => "Приховати файли",
        "Hide the names" => "Приховати назви",
        "Delete " => "Видалити ",
        "See the files" => "Переглянути файли",
        "Delete?" => "Видалити?",
        "This cannot be undone: the files do not go to the Recycle Bin. Any that is in use or has changed is left alone." => "Цю дію не можна скасувати: файли не потраплять до Кошика. Файли, які використовуються або змінилися, залишаться на місці.",
        " You also chose to empty the Recycle Bin: you will not be able to get back anything in it." => " Ти також вибрав очищення Кошика: відновити його вміст буде неможливо.",
        " Windows will then ask for an administrator; that part can also remove files that could not be listed here." => " Після цього Windows запросить права адміністратора; під час цієї операції також можуть бути видалені файли, які не вдалося показати в цьому списку.",
        "Cancel" => "Скасувати",

        "Documents" => "Документи",
        "Pictures" => "Зображення",
        "Compressed" => "Архіви",
        "Videos" => "Відео",
        "Audio" => "Аудіо",
        "Other" => "Інше",
        "Your folder" => "Твоя папка",
        "Unknown" => "Невідомо",
        "Test folder" => "Тестова папка",
        "Show the names" => "Показати назви",
        "Disk" => "Диск",
        "Downloads" => "Завантаження",
        "Large files" => "Великі файли",
        "Duplicates" => "Дублікати",
        "Duplicate files" => "Файли-дублікати",
        "Scan again" => "Сканувати знову",
        "Your folders could not be found." => "Не вдалося знайти твої папки.",
        "Moving to the Recycle Bin…" => "Переміщення до Кошика…",
        "The files in your Downloads folder" => "Файли в папці «Завантаження»",
        "The big files in your folder" => "Найбільші файли у твоїй папці",
        "Copies of 1 MB or more in your folder" => "Копії файлів розміром від 1 МБ у твоїй папці",
        "How the system disk is used" => "Використання системного диска",
        "used of" => "використано з",
        "free" => "вільно",
        "Not measured yet." => "Ще не виміряно.",
        "Make room" => "Звільнити місце",
        "Installers and files you no longer need" => "Інсталятори та файли, які більше не потрібні",
        "The files that take up the most" => "Файли, які займають найбільше місця",
        "The same content more than once" => "Однаковий вміст у кількох копіях",
        "Temporary files and caches, in the other window" => "Тимчасові файли та кеш в іншому вікні",
        "Keep only the newest" => "Залишити лише найновіший",
        "Keep only the oldest" => "Залишити лише найстаріший",
        "All" => "Усі",
        "From" => "Звідки",
        "Size" => "Розмір",
        "Any source" => "Будь-яке джерело",
        "Over" => "Понад",
        "Move to the Recycle Bin…" => "Перемістити до Кошика…",
        "One copy of each group has to stay." => "У кожній групі потрібно залишити одну копію.",
        "Looking. Nothing is changed." => "Перевірка. Нічого не змінюється.",
        "Scan to see the files." => "Запусти сканування, щоб переглянути файли.",
        "in total. You can get them back from the bin, and the space is freed when you empty it. A file that cannot go to the bin stays where it is." => "загалом. Їх можна відновити з Кошика, а місце звільниться після його очищення. Файл, який не вдасться перемістити до Кошика, залишиться на місці.",
        "Move" => "Перемістити",
        "Folder" => "Папка",
        "Date" => "Дата",
        "Name" => "Назва",
        "Sorted downwards" => "Сортування за спаданням",
        "Sorted upwards" => "Сортування за зростанням",
        "No duplicate files." => "Дублікатів файлів немає.",
        "No files to show." => "Немає файлів для показу.",
        "each" => "кожен",
        "Open its folder" => "Відкрити папку з файлом",
        "Nothing was moved." => "Нічого не переміщено.",
        "In the Recycle Bin:" => "У Кошику:",
        "changed since the scan, so they stay." => "змінилися після сканування, тому їх залишено.",
        "that cannot go to the bin, so they stay." => "не можна перемістити до Кошика, тому їх залишено.",
        "kept: no other copy was left." => "залишено: інших копій не знайдено.",

        "Never" => "Ніколи",
        "Less than a day ago" => "Менше доби тому",
        "How is your PC?" => "Як справи у твого ПК?",
        "Health check looks for what can be cleaned or switched off." => "Перевірка ПК шукає, що можна очистити або вимкнути.",
        "Health check" => "Перевірка ПК",
        "Last time" => "Остання перевірка",
        "Processes" => "Процеси",
        "Running now" => "Запущено зараз",
        "Deep cleanup" => "Глибоке очищення",
        "Startup" => "Автозапуск",
        "With Windows" => "Разом із Windows",
        "Capture" => "Знімок екрана",
        "A part of the screen, or its text" => "Область екрана або текст на ній",
        "Working…" => "Виконується…",
        "There was nothing to free." => "Немає чого звільняти.",
        "Temporary files:" => "Тимчасові файли:",
        "Memory given back:" => "Звільнено пам’яті:",
        "Deletes old temporary files and takes back memory" => "Видаляє старі тимчасові файли та звільняє пам’ять",
        "Boost" => "Прискорення",
        "Smart boost" => "Розумне прискорення",
        "Memory in use" => "Використання пам’яті",
        "What Boost does" => "Як працює прискорення",

        "Ask GitHub if there is a new version." => "Перевірити на GitHub, чи є нова версія.",
        "Check" => "Перевірити",
        "Asking GitHub…" => "Запит до GitHub…",
        "This is the latest version." => "У тебе найновіша версія.",
        "Downloading the new version…" => "Завантаження нової версії…",
        "Update" => "Оновити",
        "It could not be done; nothing has changed." => "Не вдалося виконати дію; нічого не змінено.",
        "Try again" => "Спробувати знову",
        "Performance" => "Продуктивність",
        "With 80 % of the memory in use, or 1 GB of temporary files, it deletes old temporary files and takes back memory without asking." => "Коли використовується 80 % пам’яті або накопичується 1 ГБ тимчасових файлів, застосунок без додаткового запиту видаляє застарілі тимчасові файли та звільняє пам’ять.",
        "Time in each app" => "Час роботи в кожному застосунку",
        "Counts it on this PC only, to show it in Health check." => "Облік ведеться лише на цьому ПК, щоб показувати ці дані в розділі «Перевірка ПК».",
        "Temporary files count as old after" => "Вважати тимчасові файли застарілими через",
        "General" => "Загальні",
        "Look for new versions" => "Шукати нові версії",
        "Asks GitHub once a day and tells you. It installs nothing by itself." => "Раз на день перевіряє GitHub і повідомляє про оновлення. Самостійно нічого не встановлює.",
        "Windows' own" => "Як у Windows",
        "Light" => "Світла",
        "Dark" => "Темна",
        "Theme" => "Тема",
        "Acrylic" => "Акрил",
        "Solid" => "Суцільна",
        "Background" => "Тло",
        "Language" => "Мова",
        "Notices" => "Сповіщення",
        "Downloaded documents" => "Завантажені документи",
        "Offers to open a document when it finishes downloading." => "Пропонує відкрити документ після завершення завантаження.",
        "Leftovers of uninstalled apps" => "Залишки видалених застосунків",
        "Tells you if an app leaves things behind." => "Повідомляє, якщо після видалення застосунку залишилися файли.",
        "Privacy" => "Конфіденційність",
        "RustyManager does not collect anything. It uses the Internet only when you ask: to look for new versions, check the network, measure the speed, open a page, and search or translate text, which goes to DuckDuckGo or Google. What you choose is kept in a folder of yours." => "RustyManager нічого не збирає. Він використовує інтернет лише на твій запит: для пошуку нових версій, перевірки мережі, вимірювання швидкості, відкриття сторінок, пошуку або перекладу тексту через DuckDuckGo чи Google. Твої налаштування зберігаються в окремій папці на твоєму ПК.",
        "Open its folder" => "Відкрити папку",
        "About" => "Про програму",
        "Not affiliated with Microsoft. Windows is a trademark of Microsoft." => "Проєкт не пов’язаний із Microsoft. Windows є торговельною маркою Microsoft.",
        "Source code" => "Вихідний код",
        "Start with Windows" => "Запускати разом із Windows",
        "Only its icon, next to the clock." => "У системному лотку відображається лише його піктограма.",

        "Windows says protection is on." => "За даними Windows, захист увімкнено.",
        "Windows says protection needs attention." => "За даними Windows, захист потребує уваги.",
        "Windows says protection is paused." => "За даними Windows, захист призупинено.",
        "Windows is not watching the antivirus." => "Windows не контролює роботу антивірусу.",
        "Its state could not be read." => "Не вдалося отримати його стан.",
        "No date of the last installation." => "Невідома дата останнього встановлення.",
        "None pending at the last check." => "Під час останньої перевірки оновлень не було.",
        "Pending ones could not be read." => "Не вдалося отримати список очікуваних оновлень.",
        "Network adapter" => "Мережевий адаптер",
        "Plug in the cable or join a Wi-Fi network, and check that airplane mode is off." => "Під’єднай кабель або приєднайся до мережі Wi-Fi та перевір, чи вимкнено режим польоту.",
        "Has an address" => "Отримано IP-адресу",
        "The router gave none. Restart it, or disconnect and connect again." => "Маршрутизатор не надав адресу. Перезапусти його або перепід’єднайся до мережі.",
        "Router answers" => "Маршрутизатор відповідає",
        "Some routers never answer. If the Internet works, this is fine; if not, restart the router." => "Деякі маршрутизатори не відповідають на такі запити. Якщо інтернет працює, це нормально; якщо ні — перезапусти маршрутизатор.",
        "Names are found (DNS)" => "Імена доменів визначаються (DNS)",
        "Clear the DNS cache below. If it goes on, restart the router or check your DNS servers." => "Очисти кеш DNS нижче. Якщо проблема не зникне, перезапусти маршрутизатор або перевір DNS-сервери.",
        "Internet answers" => "Інтернет відповідає",
        "Restart the router. If other devices have no Internet either, ask your provider. Some networks ask you to sign in first." => "Перезапусти маршрутизатор. Якщо інші пристрої також не мають доступу до інтернету, звернися до провайдера. У деяких мережах спочатку потрібно авторизуватися.",
        "Fine." => "Усе гаразд.",
        "Not tried." => "Не перевірено.",
        "It is not set up." => "Не налаштовано.",
        "It cannot start." => "Не вдається запустити.",
        "Not enough resources for it." => "Недостатньо ресурсів.",
        "It needs the PC to restart." => "Потрібно перезавантажити ПК.",
        "Its driver has to be installed again." => "Потрібно повторно встановити драйвер.",
        "It is turned off." => "Вимкнено.",
        "It has no driver installed." => "Драйвер не встановлено.",
        "Windows cannot load its driver." => "Windows не може завантажити драйвер.",
        "It reported a problem and was stopped." => "Пристрій повідомив про помилку, тому його зупинено.",
        "Its driver's signature cannot be checked." => "Не вдалося перевірити цифровий підпис драйвера.",
        "It is not working properly." => "Пристрій працює неправильно.",
        "code" => "код",
        "Virus & threat protection" => "Захист від вірусів і загроз",
        "Quick scan running. It can take several minutes." => "Виконується швидке сканування. Воно може тривати кілька хвилин.",
        "Quick scan finished: nothing left to do." => "Швидке сканування завершено: загроз не виявлено.",
        "The scan found something to look at, or could not finish. Windows Security has the details." => "Під час сканування виявлено елементи, які потребують уваги, або сканування не вдалося завершити. Докладні відомості доступні в Безпеці Windows.",
        "The scan could not run. Try it from Windows Security." => "Не вдалося запустити сканування. Спробуй виконати його через Безпеку Windows.",
        "Scan" => "Сканувати",
        "Open Windows Security" => "Відкрити Безпеку Windows",
        "None chosen" => "Не вибрано",
        "Connection, speed and repairs." => "Підключення, швидкість і виправлення проблем.",
        "Connected to the Internet." => "Є підключення до інтернету.",
        "No Internet connection." => "Немає підключення до інтернету.",
        "Alignment, search and buttons." => "Вирівнювання, пошук і кнопки.",
        "Windows that show up unasked." => "Вікна, які з’являються без запиту.",
        "in the last 30 days" => "за останні 30 днів",
        "Default browser" => "Браузер за замовчуванням",
        "Taskbar" => "Панель завдань",
        "Default apps" => "Застосунки за замовчуванням",
        "What opens each kind of file." => "Визначає, який застосунок відкриває кожен тип файлів.",
        "Pop-ups" => "Спливні вікна",
        "Network" => "Мережа",
        "Drivers" => "Драйвери",
        "What your devices use." => "Програмне забезпечення, потрібне пристроям.",
        "No network adapter in use" => "Немає активного мережевого адаптера",
        "Connected" => "Підключено",
        "Disconnected" => "Відключено",
        "IP address on this network" => "IP-адреса в цій мережі",
        "Gateway (router)" => "Шлюз (маршрутизатор)",
        "DNS servers" => "DNS-сервери",
        "None" => "Немає",
        "Check the connection" => "Перевірити підключення",
        "Checking…" => "Перевірка…",
        "Step by step, from your PC to the Internet." => "Перевірка всього шляху від ПК до інтернету.",
        "Connection" => "Підключення",
        "Speed test" => "Перевірка швидкості",
        "It downloads and uploads test data with Cloudflare's servers: up to about 60 MB of your data. Nothing about you is sent." => "Для перевірки завантажуються та передаються тестові дані на сервери Cloudflare: загалом може бути використано до 60 МБ трафіку. Особисті дані не надсилаються.",
        "It could not finish. Check the connection and try again." => "Не вдалося завершити перевірку. Перевір підключення та спробуй ще раз.",
        "Takes under half a minute." => "Триває менш ніж пів хвилини.",
        "Start" => "Почати",
        "Speed" => "Швидкість",
        "Download" => "Завантаження",
        "Upload" => "Відвантаження",
        "Latency" => "Затримка",
        "Repairs" => "Виправлення",
        "Clearing…" => "Очищення…",
        "Cleared." => "Очищено.",
        "It could not be cleared." => "Не вдалося очистити.",
        "Forgets remembered addresses of web sites. Harmless: they are looked up again." => "Видаляє збережені адреси вебсайтів. Це безпечно: за потреби вони визначаться знову.",
        "Clear the DNS cache" => "Очистити кеш DNS",
        "Clear" => "Очистити",
        "Windows network settings" => "Мережеві параметри Windows",
        "Optional updates" => "Необов’язкові оновлення",
        "Drivers that Windows Update offers." => "Драйвери, які пропонує Windows Update.",
        "Device Manager" => "Диспетчер пристроїв",
        "Windows' own tool for devices." => "Вбудований у Windows засіб керування пристроями.",
        "Devices with a problem" => "Проблемні пристрої",
        "No connected device reports a problem." => "Підключені пристрої не повідомляють про проблеми.",
        "Unknown device" => "Невідомий пристрій",
        "Drivers not made by Microsoft" => "Драйвери не від Microsoft",
        "None found." => "Нічого не знайдено.",

        "Home" => "Головна",
        "Protection" => "Захист",
        "Storage" => "Сховище",
        "Tools" => "Інструменти",
        "Restore" => "Відновлення",
        "Settings" => "Налаштування",
        "Startup apps" => "Застосунки автозапуску",
        "Uninstall apps" => "Видалення застосунків",
        "What fills the disk" => "Що займає місце на диску",
        "Downloaded files" => "Завантажені файли",
        "Protect" => "Захистити",
        "Feedback" => "Відгук",
        "Back" => "Назад",
        "The change could not be saved:" => "Не вдалося зберегти зміни:",

        "Old temporary files" => "Застарілі тимчасові файли",
        "Under a minute" => "Менше хвилини",
        "Starts with Windows" => "Запускаються разом із Windows",
        "Fine" => "Усе гаразд",
        "Look at it" => "Переглянути",
        "Your PC is fine" => "З ПК усе гаразд",
        "Nothing to clean" => "Немає чого очищати",
        "Nothing to clean or switch off." => "Немає чого очищати або вимикати.",
        "Choose what you want. Nothing changes until you confirm." => "Вибери потрібні дії. Нічого не зміниться без твого підтвердження.",
        "Check again" => "Перевірити знову",
        "Checking your PC…" => "Перевірка ПК…",
        "It only looks. Nothing changes." => "Виконується лише перевірка. Нічого не змінюється.",
        "Files in use are left alone." => "Файли, які використовуються, не зачіпаються.",
        "Will no longer start with Windows:" => "Більше не запускатимуться разом із Windows:",
        "stay, as they are in use or changed." => "залишаться, оскільки використовуються або змінилися.",
        "Freed:" => "Звільнено:",
        "Could not be switched off:" => "Не вдалося вимкнути:",
        "Done" => "Готово",
        "Files that can go" => "Файли, які можна видалити",
        "Windows says something needs your attention." => "За даними Windows, дещо потребує твоєї уваги.",
        "Apps that start with Windows" => "Застосунки, які запускаються разом із Windows",
        "Switch off the ones you do not need from the start." => "Вимкни ті, які не потрібні під час запуску ПК.",
        "Most used this week" => "Найчастіше використовувалися цього тижня",
        "Carry on…" => "Продовжити…",
        "You can switch them back on in Startup apps." => "Їх можна знову ввімкнути в розділі «Застосунки автозапуску».",
        "Carry on?" => "Продовжити?",
        "Carry on" => "Продовжити",

        "Processes" => "Процеси",
        "See what is open and close it" => "Переглянути запущені процеси та завершити їх",
        "Choose what starts with Windows" => "Вибрати, що запускатиметься разом із Windows",
        "Also what they leave behind" => "Також видаляє залишкові файли",
        "Find and update apps" => "Знаходити й оновлювати застосунки",
        "Show" => "Показати",
        "Search" => "Пошук",
        "End" => "Завершити",
        "Nothing here." => "Тут нічого немає.",
        "administrator" => "адміністратор",
        "Memory" => "Пам’ять",
        "Processor" => "Процесор",
        "Windows and its services, and what other users have open. They can't be closed from here." => "Процеси Windows і її служб, а також процеси інших користувачів. Їх не можна завершити звідси.",
        "Close asks it as its own X button does, so it can offer to save. Force ends it at once, and anything not saved is lost." => "Звичайне закриття працює так само, як кнопка X у вікні: застосунок може запропонувати зберегти дані. Примусове завершення зупиняє процес одразу, а незбережені дані буде втрачено.",
        "It has no window to ask you anything: it ends at once. It may be syncing or updating something, and it may start again by itself." => "У цього процесу немає вікна, у якому він міг би запитати підтвердження, тому його буде завершено одразу. Можливо, він синхронізує або оновлює дані й може запуститися знову.",
        "Force" => "Примусово завершити",

        "Alignment of the icons" => "Вирівнювання піктограм",
        "Search on the taskbar" => "Пошук на панелі завдань",
        "Task view button" => "Кнопка «Подання завдань»",
        "Widgets button" => "Кнопка віджетів",
        "Hide automatically" => "Автоматично приховувати",
        "Left" => "Ліворуч",
        "Center" => "По центру",
        "Hidden" => "Приховано",
        "Icon only" => "Лише піктограма",
        "Search box" => "Поле пошуку",
        "Icon and label" => "Піктограма й підпис",
        "Shown" => "Показано",
        "No" => "Ні",
        "Yes" => "Так",
        "Another value" => "Інше значення",
        "As Windows has it" => "Початкові параметри Windows",
        "You or a program may have changed these. Nothing is wrong with that." => "Ти або якась програма могли змінити ці параметри. У цьому немає нічого поганого.",
        "Put all back" => "Відновити все",
        "Put back" => "Відновити",
        "Undo" => "Скасувати",
        "Back to how it was before putting it back." => "Повернути стан, який був до відновлення.",
        "Change these in Windows" => "Ці параметри змінюються у Windows",
        "Windows does not let programs change them for you." => "Windows не дозволяє програмам змінювати ці параметри.",
        "Default browser and apps" => "Браузер і застосунки за замовчуванням",
        "What opens links and each kind of file." => "Визначає, що відкриває посилання та файли різних типів.",
        "File Explorer" => "Провідник",
        "How folders open and what they show." => "Визначає, як відкриваються папки та що в них показано.",
        "Taskbar settings" => "Параметри панелі завдань",
        "The rest of the taskbar." => "Інші параметри панелі завдань.",
        "You can undo it afterwards." => "Згодом цю дію можна скасувати.",
        "Put Windows' own back?" => "Відновити початкові параметри Windows?",
        "Undo?" => "Скасувати зміни?",
        "The taskbar goes back to how it was before putting it back." => "Панель завдань повернеться до стану, який був до відновлення.",
        "Done." => "Готово.",
        "It could not be changed:" => "Не вдалося змінити:",

        "Only for you" => "Лише для тебе",
        "For everyone  ·  needs an administrator" => "Для всіх користувачів · потрібні права адміністратора",
        "Switching an app off only stops it from starting with Windows. It is not uninstalled, and you can switch it back on here or in Task Manager." => "Вимкнення лише забороняє запуск застосунку разом із Windows. Сам застосунок не видаляється, і його можна знову ввімкнути тут або в Диспетчері завдань.",
        "On" => "Увімкнено",
        "Off" => "Вимкнено",
        "Apps from the Store" => "Застосунки з Microsoft Store",
        "its program was not found" => "не вдалося знайти виконуваний файл",
        "Change them in Windows' settings" => "Зміни їх у параметрах Windows",
        "Windows keeps these to itself." => "Ці параметри керуються самою Windows.",
        "Nothing was changed: Windows needs an administrator's permission for that one." => "Нічого не змінено: для цієї дії Windows потрібні права адміністратора.",
        "It is no longer there. The list is up to date now." => "Цього елемента більше немає. Список оновлено.",
        "Your files" => "Твої файли",
        "System" => "Система",
        "Temporary files and caches" => "Тимчасові файли та кеш",
        "What is in Downloads, and where it came from" => "Вміст папки «Завантаження» та джерело файлів",
        "Storage Sense" => "Контроль пам’яті",
        "Windows can free space on its own" => "Windows може самостійно звільняти місце",
        "System disk" => "Системний диск",
        "Measuring what is on it…" => "Визначення вмісту…",
        "See what fills it" => "Переглянути, що займає місце",

        "Opens in your browser." => "Відкривається в браузері.",
        "Screen" => "Екран",
        "Screenshots folder" => "Папка зі знімками екрана",
        "Record with Snipping Tool" => "Записати за допомогою Засобу захоплення фрагментів",
        "Live captions" => "Субтитри наживо",
        "Notepad" => "Блокнот",
        "Calculator" => "Калькулятор",
        "Clock" => "Годинник",
        "On the web" => "В інтернеті",
        "Translator" => "Перекладач",
        "Currency converter" => "Конвертер валют",
        "Weather" => "Погода",
        "Image search" => "Пошук зображень",
        "Calendar" => "Календар",
        "Options" => "Параметри",
        "Bar on the desktop" => "Панель на робочому столі",
        "A small bar at the top of the screen with the memory in use and capturing." => "Невелика панель у верхній частині екрана з показником використання пам’яті та засобом захоплення.",
        "Tools for selected text" => "Інструменти для виділеного тексту",
        "Select text with the mouse to copy, search or translate it. Not in every program." => "Виділи текст мишею, щоб скопіювати, знайти або перекласти його. Працює не в усіх програмах.",
        "Capture with Ctrl + Alt + C" => "Знімок екрана: Ctrl + Alt + C",
        "From any program." => "З будь-якої програми.",
        "My links" => "Мої посилання",
        "Add link" => "Додати посилання",
        "Change or remove" => "Змінити або видалити",
        "Change link" => "Змінити посилання",
        "Only web pages: http or https." => "Лише вебсторінки: http або https.",
        "Remove" => "Видалити",
        "Address" => "Адреса",

        "Last seen today" => "Востаннє помічено сьогодні",
        "Last seen yesterday" => "Востаннє помічено вчора",
        "Close pop-ups" => "Закривати спливні вікна",
        "Only the ones you choose below." => "Лише ті, які ти вибереш нижче.",
        "While this is on, small windows that other apps open on top, next to the clock, are listed here. Nothing is closed until you switch that window on, and closing it is like pressing its X. Ads inside web pages are not blocked." => "Коли цю функцію ввімкнено, тут відображаються невеликі вікна, які інші застосунки відкривають поверх інших вікон біля годинника. Нічого не закривається, доки ти не ввімкнеш закриття відповідного вікна. Воно закривається так само, як кнопкою X. Рекламу на вебсторінках ця функція не блокує.",
        "Nothing has been seen yet." => "Поки що нічого не виявлено.",
        "Window without a fixed title" => "Вікно без сталої назви",
        "Forget this list" => "Очистити цей список",
        "What was seen and what you chose." => "Виявлені вікна та вибрані тобою дії.",
        "Forget" => "Очистити",
        "No window will be closed until you choose it again." => "Жодне вікно не закриватиметься, доки ти знову не вибереш його.",
        "Forget the list?" => "Очистити список?",

        "Nothing was uninstalled: Windows did not get permission." => "Нічого не видалено: Windows не надала потрібні дозволи.",
        "Its uninstaller is no longer there. Windows' own list may be able to remove it." => "Засобу видалення більше немає. Можливо, його вдасться видалити через список програм Windows.",
        "If its uninstaller is open, finish there and press “Look again”. If you cancelled it, dismiss this." => "Якщо засіб видалення відкрито, заверши роботу в ньому та натисни «Перевірити знову». Якщо ти скасував видалення, закрий це повідомлення.",
        "Dismiss" => "Закрити",
        "Looking for what it left behind…" => "Пошук залишкових файлів…",
        "Removing…" => "Видалення…",
        "Windows' own list" => "Список програм Windows",
        "To change or repair an app." => "Для змінення або відновлення застосунку.",
        "Left behind" => "Залишкові файли",
        "Start menu shortcut that leads nowhere" => "Ярлик у меню «Пуск», який більше не працює",
        "Registry key; a copy is saved first" => "Ключ реєстру; спочатку буде збережено його копію",
        "Key for the whole computer; only shown" => "Ключ для всього комп’ютера; лише відображається",
        "Move to the Recycle Bin" => "Перемістити до Кошика",
        "Keep it all" => "Залишити все",
        "Folders and shortcuts go to the Recycle Bin, so you can get them back." => "Папки та ярлики переміщуються до Кошика, звідки їх можна відновити.",
        "Registry keys are saved to a file in RustyManager's “backups” folder and then deleted." => "Ключі реєстру спочатку зберігаються у файл у папці «backups» RustyManager, а потім видаляються.",
        "Sort by" => "Сортувати за",
        "Refresh the list" => "Оновити список",
        "Uninstall" => "Видалити",
        "Look again" => "Перевірити знову",
        "Uninstalling…" => "Видалення…",
        "Windows removes it now, with what it saved inside itself. It does not ask again." => "Windows видалить застосунок разом із даними, які він зберігає всередині себе. Повторного запиту не буде.",
        "Its own uninstaller opens, and may ask for an administrator's permission. Follow its steps; when it ends, you are shown what it left behind." => "Відкриється власний засіб видалення застосунку; можливо, він запросить права адміністратора. Виконай його інструкції. Після завершення буде показано залишкові файли.",

        "Memory in use. Open RustyManager" => "Використання пам’яті. Відкрити RustyManager",
        "Capture part of the screen" => "Зробити знімок частини екрана",
        "Text" => "Текст",
        "Read text on the screen" => "Розпізнати текст на екрані",
        "Open" => "Відкрити",
        "Open RustyManager" => "Відкрити RustyManager",
        "Show the RustyManager bar" => "Показати панель RustyManager",
        "Remove the bar (it is switched on again in Tools)" => "Прибрати панель (її можна знову ввімкнути в розділі «Інструменти»)",
        "Opens your browser with the text." => "Відкриває браузер із цим текстом.",
        "Smart boost has finished" => "Розумне прискорення завершено",
        "Toolbar on the desktop" => "Панель на робочому столі",
        "Exit" => "Вийти",
        "Maximize" => "Розгорнути",
        "Minimize" => "Згорнути",
        _ => en,
    }
}

/// Formats a count with the right Ukrainian grammatical form.
pub fn count(n: usize, one: (&str, &str), many: (&str, &str)) -> String {
    if ukrainian() {
        let word = match one.0 {
            "file" => plural(n, "файл", "файли", "файлів"),
            "item" => plural(n, "елемент", "елементи", "елементів"),
            "day" => plural(n, "день", "дні", "днів"),
            "app" => plural(n, "застосунок", "застосунки", "застосунків"),
            "process" => plural(n, "процес", "процеси", "процесів"),
            "copy" => plural(n, "копія", "копії", "копій"),
            "update pending" => plural(n, "оновлення очікує", "оновлення очікують", "оновлень очікують"),
            "setting changed" => plural(n, "налаштування змінено", "налаштування змінено", "налаштувань змінено"),
            "item removed" => plural(n, "елемент видалено", "елементи видалено", "елементів видалено"),
            "window" => plural(n, "вікно", "вікна", "вікон"),
            "closed" => plural(n, "раз закрито", "рази закрито", "разів закрито"),
            "time closed" | "times closed" => plural(n, "раз закрито", "рази закрито", "разів закрито"),
            "closed in the last 30 days" => plural(n, "раз закрито за останні 30 днів", "рази закрито за останні 30 днів", "разів закрито за останні 30 днів"),
            "chosen" => plural(n, "вибраний файл", "вибрані файли", "вибраних файлів"),
            "" => "",
            _ => uk(one.0),
        };
        return format!("{}{}", grouped(n), if word.is_empty() { String::new() } else { format!(" {word}") });
    }
    let (en, es) = if n == 1 { one } else { many };
    format!("{} {}", grouped(n), if spanish() { es } else { en })
}

fn plural(n: usize, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    let ten = n % 10;
    let hundred = n % 100;
    if ten == 1 && hundred != 11 {
        one
    } else if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) {
        few
    } else {
        many
    }
}

/// 12345 as "12,345" in English, "12.345" in Spanish and "12 345" in Ukrainian.
pub fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let sign = if ukrainian() { '\u{00A0}' } else if spanish() { '.' } else { ',' };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(sign);
        }
        out.push(c);
    }
    out
}

/// Bytes in the units Windows uses: 1 KB is 1024 bytes.
pub fn size(bytes: u64) -> String {
    const EN: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    const ES: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    const UK: [&str; 5] = ["байт", "КБ", "МБ", "ГБ", "ТБ"];
    let units = if ukrainian() { &UK } else if spanish() { &ES } else { &EN };
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1023.95 && unit < units.len() - 1 {
        value /= 1024.;
        unit += 1;
    }
    let text = if unit == 0 || value >= 99.95 { format!("{value:.0}") } else { format!("{value:.1}") };
    let text = if spanish() || ukrainian() { text.replace('.', ",") } else { text };
    let unit = if ukrainian() && unit == 0 { plural(bytes as usize, "байт", "байти", "байтів") } else { units[unit] };
    format!("{text} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_and_grouped() {
        set(Lang::English);
        assert_eq!([0, 999, 1000, 1234567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
        assert_eq!([0, 1023, 1024, 1536, 1048575, 5 << 30, 200 << 30].map(size), ["0 bytes", "1023 bytes", "1.0 KB", "1.5 KB", "1.0 MB", "5.0 GB", "200 GB"]);
        assert_eq!(count(1, ("file", "archivo"), ("files", "archivos")), "1 file");
    }

    #[test]
    fn ukrainian_numbers_and_plural_forms() {
        set(Lang::Ukrainian);
        assert_eq!(grouped(1_234_567), "1\u{00A0}234\u{00A0}567");
        assert_eq!(size(0), "0 байтів");
        assert_eq!(size(1024), "1,0 КБ");
        assert_eq!(count(1, ("file", "archivo"), ("files", "archivos")), "1 файл");
        assert_eq!(count(2, ("file", "archivo"), ("files", "archivos")), "2 файли");
        assert_eq!(count(5, ("file", "archivo"), ("files", "archivos")), "5 файлів");
        assert_eq!(count(21, ("day", "día"), ("days", "días")), "21 день");
        assert_eq!(count(1, ("window", "ventana"), ("windows", "ventanas")), "1 вікно");
        assert_eq!(count(2, ("window", "ventana"), ("windows", "ventanas")), "2 вікна");
        assert_eq!(count(5, ("window", "ventana"), ("windows", "ventanas")), "5 вікон");
        assert_eq!(count(1, ("time closed", "vez cerrada"), ("times closed", "veces cerrada")), "1 раз закрито");
        assert_eq!(count(5, ("time closed", "vez cerrada"), ("times closed", "veces cerrada")), "5 разів закрито");
        assert_eq!(count(12, ("closed in the last 30 days", "cerrada"), ("closed in the last 30 days", "cerradas")), "12 разів закрито за останні 30 днів");
        assert_eq!(count(5, ("closed", "cerrada"), ("closed", "cerradas")), "5 разів закрито");
        assert_eq!(tr("Home", "Inicio"), "Головна");
    }
}
