-- Records that cross to SystemVerilog and are registered on a clock: a
-- record port in both directions, a record signal, and a record that holds
-- another one beside a boolean and a negative integer.
library ieee;
use ieee.std_logic_1164.all;

package reg_pkg is
  type word_t is record
    a : std_ulogic_vector(3 downto 0);
    b : std_ulogic;
  end record;
  type stage_t is record
    hdr : word_t;
    data : std_ulogic_vector(7 downto 0);
    ok : boolean;
    n : integer range -8 to 7;
  end record;
end package;

library ieee;
use ieee.std_logic_1164.all;
use work.reg_pkg.all;

entity record_register is
  port (
    clk : in std_ulogic;
    d : in word_t;
    q : out word_t;
    qv : out std_ulogic_vector(7 downto 0);
    neg : out boolean);
end entity;

architecture rtl of record_register is
  signal r1 : word_t := (a => "0000", b => '0');
  signal r2 : stage_t := (hdr => (a => "0000", b => '0'), data => x"00", ok => false, n => 0);
begin
  process (clk)
  begin
    if rising_edge(clk) then
      r1 <= d;
      r2.hdr <= r1;
      r2.data <= r2.hdr.a & r1.a;
      r2.ok <= not r2.ok;
      r2.n <= -3;
    end if;
  end process;
  q <= r2.hdr;
  qv <= r2.data;
  neg <= r2.ok and r2.n < 0;
end architecture;
