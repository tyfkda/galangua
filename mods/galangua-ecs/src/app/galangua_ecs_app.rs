use hecs::{CommandBuffer, World};

use galangua_common::app::consts::*;
use galangua_common::app::game::star_manager::StarManager;
use galangua_common::app::score_holder::ScoreHolder;
use galangua_common::framework::types::Vec2I;
use galangua_common::framework::{AppTrait, RendererTrait, SystemTrait, VKey};
use galangua_common::util::fps_calc::{FpsCalc, TimerTrait};
use galangua_common::util::pad::{Pad, PadBit};

use super::components::*;
use super::resources::*;
use super::system::system_player::*;
use super::system::*;

enum AppState {
    Title(Title),
    Game(Box<Game>),
}

pub struct GalanguaEcsApp<T: TimerTrait, S: SystemTrait> {
    system: S,
    pressed_key: Option<VKey>,
    state: AppState,
    pad: Pad,
    star_manager: StarManager,
    score_holder: ScoreHolder,
    fps_calc: FpsCalc<T>,

    #[cfg(debug_assertions)]
    paused: bool,
}

impl<T: TimerTrait, S: SystemTrait> GalanguaEcsApp<T, S> {
    pub fn new(timer: T, system: S) -> Self {
        let high_score = system.get_u32(KEY_HIGH_SCORE)
                .unwrap_or(DEFAULT_HIGH_SCORE);

        Self {
            system,
            pressed_key: None,
            state: AppState::Title(Title::new()),
            pad: Pad::default(),
            star_manager: StarManager::default(),
            score_holder: ScoreHolder::new(high_score),
            fps_calc: FpsCalc::new(timer),

            #[cfg(debug_assertions)]
            paused: false,
        }
    }

    fn start_game(&mut self) {
        self.state = AppState::Game(Box::new(Game::new(&self.star_manager, self.score_holder.high_score)));
    }

    fn back_to_title(&mut self) {
        let mut high_score_updated = false;
        if let AppState::Game(game_state) = &mut self.state {
            let prev_high_score = self.score_holder.high_score;
            self.score_holder = game_state.get_score_holder();
            high_score_updated = self.score_holder.high_score > prev_high_score;
            self.star_manager = game_state.get_star_manager().clone();  // Write back.
            self.star_manager.set_stop(false);
            self.state = AppState::Title(Title::new());

            #[cfg(debug_assertions)]
            { self.paused = false; }
        }

        if high_score_updated {
            self.on_high_score_updated();
        }
    }

    fn on_high_score_updated(&mut self) {
        self.system.set_u32(KEY_HIGH_SCORE, self.score_holder.high_score);
    }
}

impl<R: RendererTrait, T: TimerTrait, S: SystemTrait> AppTrait<R> for GalanguaEcsApp<T, S> {
    fn on_key(&mut self, vkey: VKey, down: bool) {
        self.pad.on_key(vkey, down);
        if down {
            self.pressed_key = Some(vkey);
        }
    }

    fn on_joystick_axis(&mut self, axis_index: u8, dir: i8) {
        self.pad.on_joystick_axis(axis_index, dir);
    }

    fn on_joystick_button(&mut self, button_index: u8, down: bool) {
        self.pad.on_joystick_button(button_index, down);
    }

    fn init(&mut self, renderer: &mut R) {
        renderer.load_textures("assets", &["chr.png", "font.png"]);
        renderer.load_sprite_sheet("assets/chr.json");
    }

    fn update(&mut self) -> bool {
        self.pad.update();

        if self.pressed_key == Some(VKey::Escape) {
            match &self.state {
                AppState::Title(_title) => {
                    self.pressed_key = None;
                    return false;
                }
                _ => self.back_to_title(),
            }
        }

        #[cfg(debug_assertions)]
        {
            if self.pressed_key == Some(VKey::Return) {
                self.paused = !self.paused;
            }
            if self.paused && self.pressed_key != Some(VKey::S) {
                self.pressed_key = None;
                return true;
            }
        }

        match &mut self.state {
            AppState::Title(title) => {
                if let Some(value) = title.update(&self.pad, &mut self.star_manager) {
                    if value {
                        self.start_game();
                    } else {
                        return false;
                    }
                }
            }
            AppState::Game(game) => {
                if !game.update(&self.pad, &mut self.system) {
                    self.back_to_title();
                }
            }
        };
        self.pressed_key = None;
        true
    }

    fn draw(&mut self, renderer: &mut R) {
        match &self.state {
            AppState::Title(title) => title.draw(&self.star_manager, &self.score_holder, self.system.is_touch_device(), renderer),
            AppState::Game(game) => game.draw(renderer),
        }

        self.fps_calc.update();

        #[cfg(debug_assertions)]
        {
            renderer.set_texture_color_mod("font", 128, 128, 128);
            renderer.draw_str("font", 23 * 8, 0 * 8, &format!("FPS{:2}", self.fps_calc.fps()));
        }
    }
}

struct Title {
    frame_count: u32,
}

impl Title {
    fn new() -> Self {
        Self {
            frame_count: 0,
        }
    }

    fn update(&mut self, pad: &Pad, star_manager: &mut StarManager) -> Option<bool> {
        self.frame_count = self.frame_count.wrapping_add(1);

        star_manager.update();

        if pad.is_trigger(PadBit::A) {
            return Some(true);
        }
        None
    }

    fn draw(&self, star_manager: &StarManager, score_holder: &ScoreHolder, is_touch_device: bool, renderer: &mut impl RendererTrait) {
        renderer.set_draw_color(0, 0, 0);
        renderer.clear();

        star_manager.draw(renderer);

        renderer.set_texture_color_mod("font", 255, 255, 255);
        renderer.draw_str("font", 10 * 8, 8 * 8, "GALANGUA");

        if self.frame_count & 32 == 0 {
            let msg = if is_touch_device {
                "PRESS \"SHOT\" TO START"
            } else {
                "PRESS SPACE KEY TO START"
            };
            renderer.draw_str("font", (28 - msg.len() as i32) / 2 * 8, 25 * 8, msg);
        }
        score_holder.draw(renderer, true);

        renderer.set_texture_color_mod("font", 128, 128, 128);
        renderer.draw_str("font", WIDTH - (VERSION.len() as i32) * 8, HEIGHT - 1 * 8, VERSION);
    }
}

struct Game {
    world: World,
    resources: Resources,
    commands: CommandBuffer,
}

impl Game {
    fn new(star_manager: &StarManager, high_score: u32) -> Self {
        let resources = Resources::new(star_manager.clone(), high_score);

        let mut world = World::new();
        world.spawn((
            new_player(),
            Posture(Vec2I::new(CENTER_X, PLAYER_Y), 0),
            player_coll_rect(),
            player_sprite(),
        ));

        Self {
            world,
            resources,
            commands: CommandBuffer::new(),
        }
    }

    fn update(&mut self, pad: &Pad, system: &mut impl SystemTrait) -> bool {
        let world = &mut self.world;
        let res = &mut self.resources;
        let commands = &mut self.commands;

        update_game_controller(
            world,
            &mut res.game_info,
            &mut res.stage_indicator,
            &mut res.formation,
            &mut res.appearance_manager,
            &mut res.attack_manager,
            &mut res.eneshot_spawner,
            &mut res.star_manager,
            &mut res.sound_queue,
            commands,
        );
        move_star(&mut res.star_manager);
        move_player(world, pad, &mut res.game_info, &mut res.attack_manager, commands);
        fire_myshot(world, pad, &mut res.sound_queue, commands);
        move_myshot(world, commands);
        move_formation(&mut res.formation);
        run_appearance_manager(
            world,
            &mut res.appearance_manager,
            &mut res.attack_manager,
            &mut res.formation,
            &mut res.game_info,
            commands,
        );
        commands.run_on(world);

        run_attack_manager(
            world,
            &mut res.attack_manager,
            &mut res.sound_queue,
            &mut res.game_info,
            commands,
        );
        move_zako(
            world,
            &res.formation,
            &mut res.eneshot_spawner,
            &mut res.sound_queue,
            &mut res.game_info,
            commands,
        );
        animate_zako(world, &res.game_info);
        move_owl(
            world,
            &res.formation,
            &mut res.eneshot_spawner,
            &mut res.sound_queue,
            &mut res.game_info,
            commands,
        );
        animate_owl(world, &res.game_info);
        move_troops(world);
        move_tractor_beam(
            world,
            &mut res.game_info,
            &mut res.star_manager,
            &mut res.attack_manager,
            &mut res.sound_queue,
            commands,
        );
        commands.run_on(world);

        spawn_eneshot(world, &mut res.eneshot_spawner, &res.game_info, commands);
        move_eneshot(world, commands);
        coll_check_myshot_enemy(
            world,
            &mut res.star_manager,
            &mut res.attack_manager,
            &mut res.eneshot_spawner,
            &mut res.sound_queue,
            &mut res.game_info,
            commands,
        );
        coll_check_player_enemy(
            world,
            &mut res.star_manager,
            &mut res.appearance_manager,
            &mut res.attack_manager,
            &mut res.sound_queue,
            &mut res.eneshot_spawner,
            &mut res.game_info,
            commands,
        );
        coll_check_player_eneshot(
            world,
            &mut res.star_manager,
            &mut res.appearance_manager,
            &mut res.attack_manager,
            &mut res.sound_queue,
            &mut res.game_info,
            commands,
        );
        recapture_fighter(world, &mut res.attack_manager, &mut res.game_info, commands);
        move_sequential_anime(world, commands);
        commands.run_on(world);

        res.sound_queue.flush(system);

        res.game_info.game_state != GameState::Finished
    }

    fn draw(&self, renderer: &mut impl RendererTrait) {
        renderer.set_draw_color(0, 0, 0);
        renderer.clear();

        draw_system(&self.world, &self.resources, renderer);
    }

    fn get_score_holder(&self) -> ScoreHolder {
        self.resources.game_info.score_holder.clone()
    }

    fn get_star_manager(&self) -> &StarManager {
        &self.resources.star_manager
    }
}
