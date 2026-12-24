//! Macros that define the parts of the format. Doc comments become the help text.

/// Defines an object: a struct whose fields are its keys. A field with `= value` can be left out
/// and then has that value; one without is required. `one_of [a, b]` after the struct says that
/// exactly one of those keys must be given.
macro_rules! object {
    (
        $(#[doc = $help:literal])*
        pub struct $Name:ident $(as $name:literal)? {
            $( $(#[doc = $key_help:literal])* $key:ident : $ty:ty $(= $default:expr)? , )*
        }
        $(one_of [$($one_of:ident),*])?
    ) => {
        $(#[doc = $help])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $Name {
            $( $(#[doc = $key_help])* pub $key: $ty, )*
        }

        impl $Name {
            /// The object's definition.
            pub fn def() -> $crate::format::ObjectDef {
                #[allow(unused_mut, unused_assignments)]
                let mut name = stringify!($Name);
                $( name = $name; )?
                $crate::format::ObjectDef {
                    name,
                    help: $crate::format::help(&[$($help),*]),
                    keys: vec![$(
                        object!(@key $key, $ty, [$($key_help),*] $(, $default)?)
                    ),*],
                    one_of: vec![$($($crate::format::key_name(stringify!($one_of))),*)?],
                }
            }

            /// Reads the keys from `object`, without looking for unknown ones.
            #[allow(unused_variables)]
            pub(crate) fn read_keys(
                object: &serde_json::Map<String, serde_json::Value>,
                reader: &mut $crate::format::Reader,
            ) -> Option<Self> {
                $( let $key: Option<$ty> = {
                    let name = $crate::format::key_name(stringify!($key));
                    match object.get(&name) {
                        Some(value) => reader.key(&name, |r| {
                            <$ty as $crate::format::Format>::read(value, r)
                        }),
                        None => object!(@absent reader, name $(, $default)?),
                    }
                }; )*
                reader.one_of(object, &[$($($crate::format::key_name(stringify!($one_of))),*)?]);
                Some(Self { $( $key: $key?, )* })
            }
        }

        impl $crate::format::Format for $Name {
            fn shape() -> $crate::format::Shape {
                $crate::format::Shape::Object(Self::def)
            }

            fn read(
                json: &serde_json::Value,
                reader: &mut $crate::format::Reader,
            ) -> Option<Self> {
                let object = reader.object(json)?;
                let known = [$($crate::format::key_name(stringify!($key))),*];
                reader.unknown_keys(object, &known);
                Self::read_keys(object, reader)
            }

            #[allow(unused_mut)]
            fn write(&self) -> serde_json::Value {
                let mut object = serde_json::Map::new();
                $( if object!(@differs self.$key, $ty $(, $default)?) {
                    object.insert(
                        $crate::format::key_name(stringify!($key)),
                        $crate::format::Format::write(&self.$key),
                    );
                } )*
                serde_json::Value::Object(object)
            }
        }
    };

    (@key $key:ident, $ty:ty, [$($help:literal),*]) => {
        $crate::format::KeyDef {
            name: $crate::format::key_name(stringify!($key)),
            help: $crate::format::help(&[$($help),*]),
            shape: <$ty as $crate::format::Format>::shape(),
            required: true,
            default: None,
        }
    };
    (@key $key:ident, $ty:ty, [$($help:literal),*], $default:expr) => {{
        let default: $ty = $default;
        let default = $crate::format::Format::write(&default);
        $crate::format::KeyDef {
            required: false,
            default: (!default.is_null()).then_some(default),
            ..object!(@key $key, $ty, [$($help),*])
        }
    }};

    (@absent $reader:ident, $name:ident) => {{
        $reader.problem(format!("missing key {:?}", $name));
        None
    }};
    (@absent $reader:ident, $name:ident, $default:expr) => { Some($default) };

    (@differs $value:expr, $ty:ty) => { true };
    (@differs $value:expr, $ty:ty, $default:expr) => {{
        let default: $ty = $default;
        $value != default
    }};
}

/// Defines a choice between words.
macro_rules! words {
    (
        $(#[doc = $help:literal])*
        pub enum $Name:ident {
            $( $(#[doc = $word_help:literal])* $Word:ident = $word:literal , )*
        }
    ) => {
        $(#[doc = $help])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $Name {
            $( $(#[doc = $word_help])* $Word, )*
        }

        impl $crate::format::Format for $Name {
            fn shape() -> $crate::format::Shape {
                $crate::format::Shape::Words(vec![$( $crate::format::WordDef {
                    name: $word,
                    help: $crate::format::help(&[$($word_help),*]),
                } ),*])
            }

            fn read(
                json: &serde_json::Value,
                reader: &mut $crate::format::Reader,
            ) -> Option<Self> {
                match json.as_str() {
                    $( Some($word) => Some(Self::$Word), )*
                    _ => {
                        reader.wrong_type(&["one of", $(concat!(" ", $word)),*].join(""), json);
                        None
                    }
                }
            }

            fn write(&self) -> serde_json::Value {
                serde_json::Value::from(match self { $( Self::$Word => $word, )* })
            }
        }
    };
}

/// Defines a choice written as a word, or as an object with one key when it takes a value.
macro_rules! tagged {
    (
        $(#[doc = $help:literal])*
        pub enum $Name:ident {
            $( $(#[doc = $var_help:literal])* $Variant:ident $(($ty:ty))? = $tag:literal , )*
        }
    ) => {
        $(#[doc = $help])*
        #[derive(Debug, Clone, PartialEq)]
        pub enum $Name {
            $( $(#[doc = $var_help])* $Variant $(($ty))?, )*
        }

        impl $Name {
            /// The forms it takes.
            pub fn variants() -> Vec<$crate::format::VariantDef> {
                vec![$( $crate::format::VariantDef {
                    name: $tag,
                    help: $crate::format::help(&[$($var_help),*]),
                    shape: tagged!(@shape $($ty)?),
                } ),*]
            }
        }

        impl $crate::format::Format for $Name {
            fn shape() -> $crate::format::Shape {
                $crate::format::Shape::Tagged(stringify!($Name), Self::variants)
            }

            fn read(
                json: &serde_json::Value,
                reader: &mut $crate::format::Reader,
            ) -> Option<Self> {
                let (tag, value) = match json {
                    serde_json::Value::String(word) => (word.as_str(), None),
                    serde_json::Value::Object(object) if object.len() == 1 => {
                        let (key, value) = object.iter().next()?;
                        (key.as_str(), Some(value))
                    }
                    _ => {
                        let expected = ["one of", $(concat!(" ", $tag)),*].join("");
                        reader.wrong_type(&expected, json);
                        return None;
                    }
                };
                match tag {
                    $( $tag => tagged!(@read reader, value, $Variant, $tag $(, $ty)?), )*
                    _ => {
                        let expected = ["one of", $(concat!(" ", $tag)),*].join("");
                        reader.problem(format!("unknown {tag:?}; expected {expected}"));
                        None
                    }
                }
            }

            fn write(&self) -> serde_json::Value {
                $( tagged!(@write self, $Variant, $tag $(, $ty)?); )*
                unreachable!("every variant is written above")
            }
        }
    };

    (@shape) => { None };
    (@shape $ty:ty) => { Some(<$ty as $crate::format::Format>::shape()) };

    (@read $reader:ident, $value:ident, $Variant:ident, $tag:literal) => {{
        if $value.is_some() {
            $reader.problem(concat!("takes no value; write \"", $tag, "\""));
            return None;
        }
        Some(Self::$Variant)
    }};
    (@read $reader:ident, $value:ident, $Variant:ident, $tag:literal, $ty:ty) => {{
        let Some(value) = $value else {
            $reader.problem(concat!("needs a value; write { \"", $tag, "\": ... }"));
            return None;
        };
        $reader
            .key($tag, |r| <$ty as $crate::format::Format>::read(value, r))
            .map(Self::$Variant)
    }};

    (@write $self:ident, $Variant:ident, $tag:literal) => {
        if let Self::$Variant = $self {
            return serde_json::Value::from($tag);
        }
    };
    (@write $self:ident, $Variant:ident, $tag:literal, $ty:ty) => {
        if let Self::$Variant(value) = $self {
            return serde_json::json!({ $tag: $crate::format::Format::write(value) });
        }
    };
}

/// Defines the step types: an object for each, and [`Action`](crate::Action) to choose one.
macro_rules! steps {
    ($(
        $(#[doc = $help:literal])*
        $Name:ident = $name:literal { $($keys:tt)* } $(one_of [$($one_of:ident),*])? ,
    )*) => {
        $( object! {
            $(#[doc = $help])*
            pub struct $Name as $name { $($keys)* }
            $(one_of [$($one_of),*])?
        } )*

        /// What a step does: the step type that `do` names, with its keys.
        #[derive(Debug, Clone, PartialEq)]
        pub enum Action {
            $( $(#[doc = $help])* $Name($Name), )*
        }

        impl Action {
            /// Every step type's definition.
            pub fn defs() -> Vec<$crate::format::ObjectDef> {
                vec![$( $Name::def() ),*]
            }

            /// The step type's definition.
            pub fn def(&self) -> $crate::format::ObjectDef {
                match self { $( Self::$Name(_) => $Name::def(), )* }
            }

            /// The step type, as `do` names it.
            pub fn name(&self) -> &'static str {
                match self { $( Self::$Name(_) => $name, )* }
            }

            /// Reads the keys of step type `name` from a step, which must be a known one.
            fn read_keys(
                name: &str,
                step: &serde_json::Map<String, serde_json::Value>,
                reader: &mut $crate::format::Reader,
            ) -> Option<Self> {
                match name {
                    $( $name => $Name::read_keys(step, reader).map(Self::$Name), )*
                    _ => None,
                }
            }

            fn write_keys(&self) -> serde_json::Value {
                match self { $( Self::$Name(a) => $crate::format::Format::write(a), )* }
            }
        }
    };
}
