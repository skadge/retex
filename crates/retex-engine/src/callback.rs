//! The callbacks of LuaTeX (manual §9) by name.

/// Defines [`Callback`] from the names, in the order of
/// `callback.list()`.
macro_rules! callbacks {
    ($($variant:ident $name:literal),* $(,)?) => {
        /// A callback LuaTeX knows, as `callback.list()` returns them in
        /// LuaHBTeX 1.22.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Callback {
            $(#[doc = concat!("`", $name, "`.")] $variant,)*
        }

        impl Callback {
            /// Every callback; the position of each is its discriminant,
            /// and the number `callback.register` returns.
            pub const ALL: &[Callback] = &[$(Callback::$variant),*];

            /// Its name in Lua.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Callback::$variant => $name,)*
                }
            }

            /// The callback of that name.
            pub fn from_name(name: &str) -> Option<Callback> {
                match name {
                    $($name => Some(Callback::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

callbacks! {
    AppendToVlistFilter "append_to_vlist_filter",
    BuildPageInsert "build_page_insert",
    BuildpageFilter "buildpage_filter",
    CallEdit "call_edit",
    ContributeFilter "contribute_filter",
    DefineFont "define_font",
    FindCidmapFile "find_cidmap_file",
    FindDataFile "find_data_file",
    FindEncFile "find_enc_file",
    FindFontFile "find_font_file",
    FindFormatFile "find_format_file",
    FindImageFile "find_image_file",
    FindMapFile "find_map_file",
    FindOpentypeFile "find_opentype_file",
    FindOutputFile "find_output_file",
    FindPkFile "find_pk_file",
    FindReadFile "find_read_file",
    FindTruetypeFile "find_truetype_file",
    FindType1File "find_type1_file",
    FindVfFile "find_vf_file",
    FindWriteFile "find_write_file",
    FinishPdffile "finish_pdffile",
    FinishPdfpage "finish_pdfpage",
    FinishSynctex "finish_synctex",
    FontDescriptorObjnumProvider "font_descriptor_objnum_provider",
    GlyphInfo "glyph_info",
    GlyphNotFound "glyph_not_found",
    GlyphStreamProvider "glyph_stream_provider",
    HpackFilter "hpack_filter",
    HpackQuality "hpack_quality",
    Hyphenate "hyphenate",
    InputLevelString "input_level_string",
    InsertLocalPar "insert_local_par",
    Kerning "kerning",
    Ligaturing "ligaturing",
    LinebreakFilter "linebreak_filter",
    MakeExtensible "make_extensible",
    MlistToHlist "mlist_to_hlist",
    NewGraf "new_graf",
    OpenReadFile "open_read_file",
    PageOrderIndex "page_order_index",
    PostLinebreakFilter "post_linebreak_filter",
    PreDump "pre_dump",
    PreLinebreakFilter "pre_linebreak_filter",
    PreOutputFilter "pre_output_filter",
    ProcessInputBuffer "process_input_buffer",
    ProcessJobname "process_jobname",
    ProcessOutputBuffer "process_output_buffer",
    ProcessPdfImageContent "process_pdf_image_content",
    ProcessRule "process_rule",
    ProvideCharprocData "provide_charproc_data",
    ReadCidmapFile "read_cidmap_file",
    ReadDataFile "read_data_file",
    ReadEncFile "read_enc_file",
    ReadFontFile "read_font_file",
    ReadMapFile "read_map_file",
    ReadOpentypeFile "read_opentype_file",
    ReadPkFile "read_pk_file",
    ReadTruetypeFile "read_truetype_file",
    ReadType1File "read_type1_file",
    ReadVfFile "read_vf_file",
    ShowErrorHook "show_error_hook",
    ShowErrorMessage "show_error_message",
    ShowIgnoredErrorMessage "show_ignored_error_message",
    ShowLuaErrorHook "show_lua_error_hook",
    ShowWarningMessage "show_warning_message",
    StartFile "start_file",
    StartPageNumber "start_page_number",
    StartRun "start_run",
    StopFile "stop_file",
    StopPageNumber "stop_page_number",
    StopRun "stop_run",
    VpackFilter "vpack_filter",
    VpackQuality "vpack_quality",
    WrapupRun "wrapup_run",
}

#[cfg(test)]
mod tests {
    use super::Callback;

    #[test]
    fn names_and_positions() {
        for (i, &cb) in Callback::ALL.iter().enumerate() {
            assert_eq!(cb as usize, i);
            assert_eq!(Callback::from_name(cb.name()), Some(cb));
        }
        assert_eq!(Callback::from_name("no_such_callback"), None);
    }
}
