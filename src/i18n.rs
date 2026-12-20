use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, OnceLock},
};

static STATE: OnceLock<Mutex<I18nState>> = OnceLock::new();

#[derive(Clone, Debug)]
struct I18nState {
    locale: String,
    rtl: bool,
    catalog: HashMap<String, String>,
}

pub(crate) const SUPPORTED_LOCALES: &[(&str, &str)] = &[
    ("en", "English"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("pt-BR", "Português (Brasil)"),
    ("ar", "العربية (RTL preview)"),
];

const RTL_LANGUAGES: &[&str] = &["ar", "he", "fa", "ur", "ps", "yi", "dv", "ku", "ckb"];

pub(crate) fn normalize_locale(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return "en".to_owned();
    }
    let language = trimmed
        .split(['-', '_'])
        .next()
        .unwrap_or("en")
        .to_ascii_lowercase();
    if language == "pt" {
        return "pt-BR".to_owned();
    }
    if SUPPORTED_LOCALES.iter().any(|(code, _)| *code == language) {
        language
    } else {
        "en".to_owned()
    }
}

fn raw_language(locale: &str) -> String {
    locale
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("en")
        .to_ascii_lowercase()
}

pub(crate) fn language_of(locale: &str) -> String {
    raw_language(&normalize_locale(locale))
}

pub(crate) fn is_rtl_locale(locale: &str) -> bool {
    RTL_LANGUAGES.contains(&raw_language(locale).as_str())
}

fn state() -> &'static Mutex<I18nState> {
    STATE.get_or_init(|| {
        Mutex::new(I18nState {
            locale: "en".to_owned(),
            rtl: false,
            catalog: builtin_catalog("en"),
        })
    })
}

pub(crate) fn configure(locale: &str, data_dir: Option<&Path>) {
    let normalized = normalize_locale(locale);
    let mut catalog = builtin_catalog(&normalized);
    if let Some(directory) = data_dir {
        let locales_dir = directory.join("locales");
        let candidates = [
            format!("{normalized}.json"),
            format!("{}.json", language_of(&normalized)),
        ];
        for name in candidates {
            let path = locales_dir.join(name);
            if let Ok(bytes) = std::fs::read(&path)
                && let Ok(overrides) = serde_json::from_slice::<HashMap<String, String>>(&bytes)
            {
                catalog.extend(overrides);
                break;
            }
        }
    }
    let rtl = is_rtl_locale(&normalized);
    let mut guard = state().lock().unwrap_or_else(|poison| poison.into_inner());
    guard.locale = normalized;
    guard.rtl = rtl;
    guard.catalog = catalog;
}

#[cfg(test)]
pub(crate) fn current_locale() -> String {
    state()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .locale
        .clone()
}

pub(crate) fn is_rtl() -> bool {
    state()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .rtl
}

pub(crate) fn text_direction() -> &'static str {
    if is_rtl() { "rtl" } else { "ltr" }
}

pub(crate) fn t(key: &str) -> String {
    let guard = state().lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some(value) = guard.catalog.get(key) {
        return value.clone();
    }
    drop(guard);
    builtin_catalog("en")
        .remove(key)
        .unwrap_or_else(|| key.to_owned())
}

pub(crate) fn command_label(id: &str, fallback: &str) -> String {
    let key = format!("command.{id}");
    let guard = state().lock().unwrap_or_else(|poison| poison.into_inner());
    guard.catalog.get(&key).cloned().unwrap_or_else(|| fallback.to_owned())
}

fn builtin_catalog(locale: &str) -> HashMap<String, String> {
    let pairs: &[(&str, &str)] = match language_of(locale).as_str() {
        "es" => SPANISH,
        "fr" => FRENCH,
        "de" => GERMAN,
        "pt" => PORTUGUESE,
        "ar" => ARABIC,
        _ => ENGLISH,
    };
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

const ENGLISH: &[(&str, &str)] = &[
    ("settings.title", "Settings"),
    ("settings.sections", "SECTIONS"),
    ("settings.search_hint", "Search settings and commands..."),
    ("settings.save", "Save settings"),
    ("settings.close", "Close"),
    ("settings.import_json", "Import JSON"),
    ("settings.export_json", "Export JSON"),
    ("settings.section.general", "General"),
    ("settings.section.appearance", "Appearance"),
    ("settings.section.typography", "Typography"),
    ("settings.section.keys", "Keys"),
    ("settings.section.ai", "AI"),
    ("settings.section.language_servers", "Language servers"),
    ("settings.section.workspace", "Workspace"),
    ("settings.section.terminal", "Terminal"),
    ("settings.section.files_safety", "Files & safety"),
    ("settings.section.ui_icons", "UI & icons"),
    ("settings.section.languages", "Languages"),
    ("settings.section.accessibility", "Accessibility"),
    ("settings.section.release", "Diagnostics & updates"),
    ("settings.accessibility.title", "Accessibility"),
    ("settings.accessibility.subtitle", "Keyboard focus, motion, scaling, contrast, and language"),
    ("settings.release.title", "Diagnostics & updates"),
    ("settings.release.subtitle", "Crash reports, diagnostics bundles, updates, and shell integration"),
    ("settings.font_scale", "Interface scale"),
    ("settings.color_blind_palette", "Diagnostic colors"),
    ("settings.locale", "Interface language"),
    ("settings.reduced_motion", "Reduce motion (disable smooth scrolling and animations)"),
    ("settings.animations", "Animations"),
    ("settings.copy_diagnostics", "Copy diagnostics"),
    ("settings.export_diagnostics", "Export diagnostics bundle"),
    ("settings.check_updates", "Check for updates"),
    ("settings.restart_update", "Restart to install update"),
    ("settings.register_shell", "Register file associations"),
    ("settings.unregister_shell", "Unregister shell integration"),
    ("command.copy_diagnostics", "Help: Copy diagnostics"),
    ("command.export_diagnostics", "Help: Export diagnostics bundle"),
    ("command.check_updates", "Help: Check for updates"),
    ("command.restart_update", "Help: Restart to install update"),
    ("command.register_shell", "Help: Register file associations and Open with Nova"),
    ("command.unregister_shell", "Help: Unregister shell integration"),
];

const SPANISH: &[(&str, &str)] = &[
    ("settings.title", "Configuración"),
    ("settings.sections", "SECCIONES"),
    ("settings.search_hint", "Buscar ajustes y comandos..."),
    ("settings.save", "Guardar ajustes"),
    ("settings.close", "Cerrar"),
    ("settings.import_json", "Importar JSON"),
    ("settings.export_json", "Exportar JSON"),
    ("settings.section.general", "General"),
    ("settings.section.appearance", "Apariencia"),
    ("settings.section.typography", "Tipografía"),
    ("settings.section.keys", "Atajos"),
    ("settings.section.language_servers", "Servidores de lenguaje"),
    ("settings.section.workspace", "Espacio de trabajo"),
    ("settings.section.terminal", "Terminal"),
    ("settings.section.files_safety", "Archivos y seguridad"),
    ("settings.section.ui_icons", "Interfaz e iconos"),
    ("settings.section.languages", "Lenguajes"),
    ("settings.section.accessibility", "Accesibilidad"),
    ("settings.section.release", "Diagnóstico y actualizaciones"),
    ("settings.accessibility.title", "Accesibilidad"),
    ("settings.accessibility.subtitle", "Foco de teclado, movimiento, escala, contraste e idioma"),
    ("settings.release.title", "Diagnóstico y actualizaciones"),
    ("settings.release.subtitle", "Informes de errores, paquetes de diagnóstico, actualizaciones e integración del sistema"),
    ("settings.font_scale", "Escala de la interfaz"),
    ("settings.color_blind_palette", "Colores de diagnóstico"),
    ("settings.locale", "Idioma de la interfaz"),
    ("settings.reduced_motion", "Reducir movimiento (desactivar desplazamiento suave y animaciones)"),
    ("settings.animations", "Animaciones"),
    ("settings.copy_diagnostics", "Copiar diagnóstico"),
    ("settings.export_diagnostics", "Exportar paquete de diagnóstico"),
    ("settings.check_updates", "Buscar actualizaciones"),
    ("settings.restart_update", "Reiniciar para instalar la actualización"),
    ("settings.register_shell", "Registrar asociaciones de archivos"),
    ("settings.unregister_shell", "Desregistrar integración del sistema"),
    ("command.copy_diagnostics", "Ayuda: Copiar diagnóstico"),
    ("command.export_diagnostics", "Ayuda: Exportar paquete de diagnóstico"),
    ("command.check_updates", "Ayuda: Buscar actualizaciones"),
    ("command.restart_update", "Ayuda: Reiniciar para instalar la actualización"),
    ("command.register_shell", "Ayuda: Registrar asociaciones y Abrir con Nova"),
    ("command.unregister_shell", "Ayuda: Desregistrar integración del sistema"),
];

const FRENCH: &[(&str, &str)] = &[
    ("settings.title", "Paramètres"),
    ("settings.sections", "SECTIONS"),
    ("settings.search_hint", "Rechercher paramètres et commandes..."),
    ("settings.save", "Enregistrer"),
    ("settings.close", "Fermer"),
    ("settings.import_json", "Importer JSON"),
    ("settings.export_json", "Exporter JSON"),
    ("settings.section.general", "Général"),
    ("settings.section.appearance", "Apparence"),
    ("settings.section.typography", "Typographie"),
    ("settings.section.keys", "Raccourcis"),
    ("settings.section.language_servers", "Serveurs de langage"),
    ("settings.section.workspace", "Espace de travail"),
    ("settings.section.terminal", "Terminal"),
    ("settings.section.files_safety", "Fichiers et sécurité"),
    ("settings.section.ui_icons", "Interface et icônes"),
    ("settings.section.languages", "Langages"),
    ("settings.section.accessibility", "Accessibilité"),
    ("settings.section.release", "Diagnostics et mises à jour"),
    ("settings.accessibility.title", "Accessibilité"),
    ("settings.accessibility.subtitle", "Focus clavier, mouvement, échelle, contraste et langue"),
    ("settings.release.title", "Diagnostics et mises à jour"),
    ("settings.release.subtitle", "Rapports d'erreur, paquets de diagnostic, mises à jour et intégration système"),
    ("settings.font_scale", "Échelle de l'interface"),
    ("settings.color_blind_palette", "Couleurs de diagnostic"),
    ("settings.locale", "Langue de l'interface"),
    ("settings.reduced_motion", "Réduire le mouvement (désactiver le défilement fluide et les animations)"),
    ("settings.animations", "Animations"),
    ("settings.copy_diagnostics", "Copier les diagnostics"),
    ("settings.export_diagnostics", "Exporter le paquet de diagnostics"),
    ("settings.check_updates", "Rechercher des mises à jour"),
    ("settings.restart_update", "Redémarrer pour installer la mise à jour"),
    ("settings.register_shell", "Enregistrer les associations de fichiers"),
    ("settings.unregister_shell", "Désinscrire l'intégration système"),
    ("command.copy_diagnostics", "Aide : Copier les diagnostics"),
    ("command.export_diagnostics", "Aide : Exporter le paquet de diagnostics"),
    ("command.check_updates", "Aide : Rechercher des mises à jour"),
    ("command.restart_update", "Aide : Redémarrer pour installer la mise à jour"),
    ("command.register_shell", "Aide : Enregistrer les associations et Ouvrir avec Nova"),
    ("command.unregister_shell", "Aide : Désinscrire l'intégration système"),
];

const GERMAN: &[(&str, &str)] = &[
    ("settings.title", "Einstellungen"),
    ("settings.sections", "BEREICHE"),
    ("settings.search_hint", "Einstellungen und Befehle suchen..."),
    ("settings.save", "Einstellungen speichern"),
    ("settings.close", "Schließen"),
    ("settings.import_json", "JSON importieren"),
    ("settings.export_json", "JSON exportieren"),
    ("settings.section.general", "Allgemein"),
    ("settings.section.appearance", "Darstellung"),
    ("settings.section.typography", "Typografie"),
    ("settings.section.keys", "Tastenkürzel"),
    ("settings.section.language_servers", "Sprachserver"),
    ("settings.section.workspace", "Arbeitsbereich"),
    ("settings.section.terminal", "Terminal"),
    ("settings.section.files_safety", "Dateien & Sicherheit"),
    ("settings.section.ui_icons", "Oberfläche & Symbole"),
    ("settings.section.languages", "Sprachen"),
    ("settings.section.accessibility", "Barrierefreiheit"),
    ("settings.section.release", "Diagnose & Updates"),
    ("settings.accessibility.title", "Barrierefreiheit"),
    ("settings.accessibility.subtitle", "Tastaturfokus, Bewegung, Skalierung, Kontrast und Sprache"),
    ("settings.release.title", "Diagnose & Updates"),
    ("settings.release.subtitle", "Absturzberichte, Diagnosepakete, Updates und Shell-Integration"),
    ("settings.font_scale", "Oberflächenskalierung"),
    ("settings.color_blind_palette", "Diagnosefarben"),
    ("settings.locale", "Oberflächensprache"),
    ("settings.reduced_motion", "Bewegung reduzieren (weiches Scrollen und Animationen deaktivieren)"),
    ("settings.animations", "Animationen"),
    ("settings.copy_diagnostics", "Diagnose kopieren"),
    ("settings.export_diagnostics", "Diagnosepaket exportieren"),
    ("settings.check_updates", "Nach Updates suchen"),
    ("settings.restart_update", "Neu starten, um Update zu installieren"),
    ("settings.register_shell", "Dateizuordnungen registrieren"),
    ("settings.unregister_shell", "Shell-Integration entfernen"),
    ("command.copy_diagnostics", "Hilfe: Diagnose kopieren"),
    ("command.export_diagnostics", "Hilfe: Diagnosepaket exportieren"),
    ("command.check_updates", "Hilfe: Nach Updates suchen"),
    ("command.restart_update", "Hilfe: Neu starten, um Update zu installieren"),
    ("command.register_shell", "Hilfe: Dateizuordnungen und Mit Nova öffnen registrieren"),
    ("command.unregister_shell", "Hilfe: Shell-Integration entfernen"),
];

const PORTUGUESE: &[(&str, &str)] = &[
    ("settings.title", "Configurações"),
    ("settings.sections", "SEÇÕES"),
    ("settings.search_hint", "Pesquisar configurações e comandos..."),
    ("settings.save", "Salvar configurações"),
    ("settings.close", "Fechar"),
    ("settings.import_json", "Importar JSON"),
    ("settings.export_json", "Exportar JSON"),
    ("settings.section.general", "Geral"),
    ("settings.section.appearance", "Aparência"),
    ("settings.section.typography", "Tipografia"),
    ("settings.section.keys", "Atalhos"),
    ("settings.section.language_servers", "Servidores de linguagem"),
    ("settings.section.workspace", "Área de trabalho"),
    ("settings.section.terminal", "Terminal"),
    ("settings.section.files_safety", "Arquivos e segurança"),
    ("settings.section.ui_icons", "Interface e ícones"),
    ("settings.section.languages", "Linguagens"),
    ("settings.section.accessibility", "Acessibilidade"),
    ("settings.section.release", "Diagnóstico e atualizações"),
    ("settings.accessibility.title", "Acessibilidade"),
    ("settings.accessibility.subtitle", "Foco de teclado, movimento, escala, contraste e idioma"),
    ("settings.release.title", "Diagnóstico e atualizações"),
    ("settings.release.subtitle", "Relatórios de falhas, pacotes de diagnóstico, atualizações e integração com o sistema"),
    ("settings.font_scale", "Escala da interface"),
    ("settings.color_blind_palette", "Cores de diagnóstico"),
    ("settings.locale", "Idioma da interface"),
    ("settings.reduced_motion", "Reduzir movimento (desativar rolagem suave e animações)"),
    ("settings.animations", "Animações"),
    ("settings.copy_diagnostics", "Copiar diagnóstico"),
    ("settings.export_diagnostics", "Exportar pacote de diagnóstico"),
    ("settings.check_updates", "Procurar atualizações"),
    ("settings.restart_update", "Reiniciar para instalar atualização"),
    ("settings.register_shell", "Registrar associações de arquivos"),
    ("settings.unregister_shell", "Remover integração com o shell"),
    ("command.copy_diagnostics", "Ajuda: Copiar diagnóstico"),
    ("command.export_diagnostics", "Ajuda: Exportar pacote de diagnóstico"),
    ("command.check_updates", "Ajuda: Procurar atualizações"),
    ("command.restart_update", "Ajuda: Reiniciar para instalar atualização"),
    ("command.register_shell", "Ajuda: Registrar associações e Abrir com Nova"),
    ("command.unregister_shell", "Ajuda: Remover integração com o shell"),
];

const ARABIC: &[(&str, &str)] = &[
    ("settings.title", "الإعدادات"),
    ("settings.sections", "الأقسام"),
    ("settings.search_hint", "ابحث في الإعدادات والأوامر..."),
    ("settings.save", "حفظ الإعدادات"),
    ("settings.close", "إغلاق"),
    ("settings.import_json", "استيراد JSON"),
    ("settings.export_json", "تصدير JSON"),
    ("settings.section.general", "عام"),
    ("settings.section.appearance", "المظهر"),
    ("settings.section.typography", "الطباعة"),
    ("settings.section.keys", "المفاتيح"),
    ("settings.section.ai", "الذكاء الاصطناعي"),
    ("settings.section.language_servers", "خوادم اللغة"),
    ("settings.section.workspace", "مساحة العمل"),
    ("settings.section.terminal", "الطرفية"),
    ("settings.section.files_safety", "الملفات والأمان"),
    ("settings.section.ui_icons", "الواجهة والأيقونات"),
    ("settings.section.languages", "اللغات"),
    ("settings.section.accessibility", "إمكانية الوصول"),
    ("settings.section.release", "التشخيص والتحديثات"),
    ("settings.accessibility.title", "إمكانية الوصول"),
    ("settings.accessibility.subtitle", "تركيز لوحة المفاتيح والحركة والتحجيم والتباين واللغة"),
    ("settings.release.title", "التشخيص والتحديثات"),
    ("settings.release.subtitle", "تقارير الأعطال وحزم التشخيص والتحديثات وتكامل النظام"),
    ("settings.font_scale", "مقياس الواجهة"),
    ("settings.color_blind_palette", "ألوان التشخيص"),
    ("settings.locale", "لغة الواجهة"),
    ("settings.reduced_motion", "تقليل الحركة (تعطيل التمرير السلس والرسوم المتحركة)"),
    ("settings.animations", "الرسوم المتحركة"),
    ("settings.copy_diagnostics", "نسخ التشخيص"),
    ("settings.export_diagnostics", "تصدير حزمة التشخيص"),
    ("settings.check_updates", "البحث عن تحديثات"),
    ("settings.restart_update", "إعادة التشغيل لتثبيت التحديث"),
    ("settings.register_shell", "تسجيل ارتباطات الملفات"),
    ("settings.unregister_shell", "إلغاء تكامل النظام"),
    ("command.copy_diagnostics", "مساعدة: نسخ التشخيص"),
    ("command.export_diagnostics", "مساعدة: تصدير حزمة التشخيص"),
    ("command.check_updates", "مساعدة: البحث عن تحديثات"),
    ("command.restart_update", "مساعدة: إعادة التشغيل لتثبيت التحديث"),
    ("command.register_shell", "مساعدة: تسجيل ارتباطات الملفات والفتح بواسطة Nova"),
    ("command.unregister_shell", "مساعدة: إلغاء تكامل النظام"),
];

#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    fn lock() -> MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    #[test]
    fn normalizes_locales_and_detects_rtl() {
        assert_eq!(normalize_locale("ES_mx"), "es");
        assert_eq!(normalize_locale("pt"), "pt-BR");
        assert_eq!(normalize_locale("xx"), "en");
        assert_eq!(normalize_locale("  "), "en");
        assert!(is_rtl_locale("ar"));
        assert!(is_rtl_locale("ar-EG"));
        assert!(is_rtl_locale("he"));
        assert!(!is_rtl_locale("fr"));
        assert!(!is_rtl_locale("en"));
        assert_eq!(language_of("pt-BR"), "pt");
        assert_eq!(language_of("fr-CA"), "fr");
    }

    #[test]
    fn translates_builtins_and_applies_community_overlays() {
        let _guard = lock();
        configure("en", None);
        assert_eq!(t("settings.title"), "Settings");
        assert_eq!(current_locale(), "en");
        assert!(!is_rtl());
        assert_eq!(text_direction(), "ltr");

        configure("es", None);
        assert_eq!(t("settings.title"), "Configuración");
        assert_eq!(t("settings.save"), "Guardar ajustes");
        assert_eq!(t("missing.key"), "missing.key");
        assert_eq!(command_label("copy_diagnostics", "fallback"), "Ayuda: Copiar diagnóstico");
        assert_eq!(command_label("not_translated", "Fallback label"), "Fallback label");

        configure("ar", None);
        assert!(is_rtl());
        assert_eq!(text_direction(), "rtl");
        assert_eq!(t("settings.title"), "الإعدادات");
        assert_eq!(t("settings.save"), "حفظ الإعدادات");
        // Keys outside the catalog fall back to English.
        assert_eq!(t("settings.untranslated_key"), "settings.untranslated_key");

        let dir = std::env::temp_dir().join(format!(
            "nova-i18n-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("locales")).unwrap();
        std::fs::write(
            dir.join("locales").join("es.json"),
            r#"{"settings.title":"Ajustes de la comunidad"}"#,
        )
        .unwrap();
        configure("es", Some(&dir));
        assert_eq!(t("settings.title"), "Ajustes de la comunidad");
        assert_eq!(t("settings.save"), "Guardar ajustes");
        let _ = std::fs::remove_dir_all(&dir);
        configure("en", None);
    }
}
